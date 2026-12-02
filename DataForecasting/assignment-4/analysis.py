"""Assignment 4: time series features, baseline forecasting methods and residual diagnostics.

Run from this folder:  python analysis.py
It reads the three CSV files, prints every number used in the report and saves the plots in figures/.

The same three series as in Assignment 3 (one variable from each multivariate dataset):
  1. NVIDIA weekly adjusted close price           (non-seasonal; from the NVIDIA price + volume dataset)
  2. VIX monthly mean close                       (non-seasonal; from the S&P 500 + VIX dataset)
  3. Euro-area real GDP, not seasonally adjusted  (quarterly, seasonal with period m = 4)

For every series (Lectures 6 and 7):
  a. the autocorrelation features: 6 for a non-seasonal series, 7 for a seasonal one
  b. the strength of the trend F_T (and of the seasonality F_S, for GDP)
  c. a train/test split; the suitable baseline methods (mean, naive, seasonal naive, drift) built on the
     training set; their forecasts plotted against the test set; RMSE and MAE (scale dependent),
     MAPE and MASE (scale independent) on the test set; the best method
  d. the residuals of the best method: time plot, ACF, histogram, mean and a Ljung-Box test
  e. the fitted values of the best method, plotted together with the training data
"""

from pathlib import Path

import matplotlib.pyplot as plt
import numpy as np
import pandas as pd
from statsmodels.nonparametric.smoothers_lowess import lowess
from statsmodels.stats.diagnostic import acorr_ljungbox
from statsmodels.tsa.seasonal import STL
from statsmodels.tsa.stattools import acf

Path("figures").mkdir(exist_ok=True)
pd.set_option("display.width", 120)

# ---------------------------------------------------------------- style (same as assignments 2 and 3)
plt.rcParams.update({
    "axes.spines.top": False,
    "axes.spines.right": False,
    "axes.grid": True,
    "axes.axisbelow": True,  # grid lines behind the data
    "grid.color": "#e6e6e6",
    "axes.titlesize": 10,
    "axes.labelsize": 9,
    "xtick.labelsize": 8,
    "ytick.labelsize": 8,
})
BLUE = "#2a78d6"
GREY = "#8c8c8c"   # significance bounds, train/test split
INK = "#333333"    # text labels
# One fixed colour per method, the same in every plot.
METHOD_COLORS = {"mean": BLUE, "naive": "#eb6834", "seasonal naive": "#1baf7a", "drift": "#eda100"}


def save(fig, name):
    fig.savefig(f"figures/{name}.png", dpi=150)
    plt.close(fig)
    print(f"saved figures/{name}.png")


def acf_values(series, lags):
    """r_1, ..., r_lags. r_k = correlation between the series and itself k periods earlier.
    (acf() also returns r_0, which is always 1, so it is skipped.)"""
    return acf(series.dropna(), nlags=lags)[1:]


def acf_plot(ax, series, lags, tick_every, lag_unit, title, ylim=(-1, 1), highlight=None):
    """ACF plot: one bar per lag k = 1..lags. The dashed lines are at ±1.96/√T:
    a bar between them is not significantly different from 0. `highlight`: a lag drawn in dark grey."""
    values = series.dropna()
    r = acf_values(values, lags)
    bound = 1.96 / np.sqrt(len(values))
    ax.vlines(np.arange(1, lags + 1), 0, r, color=BLUE, linewidth=2)
    if highlight is not None:
        ax.vlines(highlight, 0, r[highlight - 1], color=INK, linewidth=2.5)
    ax.axhline(0, color="black", linewidth=0.8)
    ax.axhline(bound, color=GREY, linestyle="--", linewidth=1)
    ax.axhline(-bound, color=GREY, linestyle="--", linewidth=1)
    ax.set_xticks(np.arange(tick_every, lags + 1, tick_every))
    ax.set_xlim(0, lags + 1)
    ax.set_ylim(*ylim)
    ax.set_xlabel(f"lag k ({lag_unit})")
    ax.set_ylabel("autocorrelation $r_k$")
    ax.set_title(title)


# ================================================================ a. autocorrelation features
def acf_features(y, m=None):
    """The autocorrelation features of Lecture 6 (feat_acf in R).

    acf1  = r_1, the first autocorrelation coefficient
    acf10 = r_1² + r_2² + ... + r_10², how much autocorrelation there is overall (0 = none, at most 10)
    Both are computed for the data, for its first difference (y_t - y_t-1) and for its second
    difference (the first difference of the first difference): 6 features.
    For a seasonal series also season_acf1 = r_m, the autocorrelation at the first seasonal lag: 7 features.
    """
    features = {}
    for prefix, x in [("", y), ("diff1_", y.diff()), ("diff2_", y.diff().diff())]:
        r = acf_values(x, 10)
        features[prefix + "acf1"] = r[0]
        features[prefix + "acf10"] = np.sum(r ** 2)
    if m is not None:
        features["season_acf1"] = acf_values(y, m)[m - 1]
    return features


def features_plot(y, m, lag_unit, title, name):
    """The first 10 bars of the ACF of the data, of the first and of the second difference:
    the features are read from these bars."""
    features = acf_features(y, m)
    fig, axes = plt.subplots(1, 3, figsize=(10, 3.3), sharey=True, layout="constrained")
    panels = [(y, "data", ""), (y.diff(), "first difference", "diff1_"),
              (y.diff().diff(), "second difference", "diff2_")]
    for ax, (x, label, prefix) in zip(axes, panels):
        text = f"{label}\nacf1 = {features[prefix + 'acf1']:.2f},   acf10 = {features[prefix + 'acf10']:.2f}"
        seasonal_panel = m is not None and prefix == ""
        if seasonal_panel:  # the seasonal feature is read from the original data: the dark bar at lag m
            text += f"\nseason_acf1 = $r_{m}$ = {features['season_acf1']:.2f} (dark bar)"
        acf_plot(ax, x, 10, 1, lag_unit, title=text, highlight=m if seasonal_panel else None)
    fig.suptitle(title)
    save(fig, name)
    return features


# ================================================================ b. strength of trend and seasonality
def strength(y, m=None, trend_window=None):
    """Strength of the trend F_T and of the seasonality F_S (Lecture 6), from y_t = T_t + S_t + R_t.

    F_T = max(0, 1 - Var(R) / Var(T + R))     T + R = the seasonally adjusted data
    F_S = max(0, 1 - Var(R) / Var(S + R))     S + R = the detrended data
    Close to 1: strong trend (seasonality); close to 0: (almost) none.

    Seasonal series: STL decomposition, robust, as in the lecture code.
    Non-seasonal series: there is no S, so y = T + R and T + R is simply the data. STL then only does
    its LOESS trend smoothing, so the trend is a LOESS smooth of the data over `trend_window` observations.
    """
    if m is not None:
        stl = STL(y, period=m, robust=True).fit()
        trend, seasonal, remainder = stl.trend, stl.seasonal, stl.resid
    else:
        t = np.arange(len(y))
        trend = pd.Series(lowess(y.to_numpy(), t, frac=trend_window / len(y), return_sorted=False), index=y.index)
        seasonal = None
        remainder = y - trend
    f_t = max(0, 1 - remainder.var() / (trend + remainder).var())
    f_s = max(0, 1 - remainder.var() / (seasonal + remainder).var()) if m is not None else None
    return f_t, f_s, trend, seasonal, remainder


def strength_plot(y, m, trend_window, title, unit, name):
    """The components behind F_T and F_S: data with trend, (seasonal,) remainder."""
    f_t, f_s, trend, seasonal, remainder = strength(y, m, trend_window)
    rows = 3 if m is not None else 2
    fig, axes = plt.subplots(rows, 1, figsize=(9, 2.3 * rows + 0.6), sharex=True, layout="constrained")
    axes[0].plot(y, color="black", linewidth=1, label="data")
    axes[0].plot(trend, color=BLUE, linewidth=2, label="trend T")
    axes[0].legend(fontsize=8)
    axes[0].set_title(f"data and trend          F_T = {f_t:.2f}")
    if m is not None:
        axes[1].plot(seasonal, color=BLUE, linewidth=1)
        axes[1].set_title(f"seasonal S          F_S = {f_s:.2f}")
    axes[-1].vlines(remainder.index, 0, remainder, color=BLUE, linewidth=1.2)
    axes[-1].axhline(0, color="black", linewidth=0.8)
    axes[-1].set_title("remainder R")
    for ax in axes:
        ax.set_ylabel(unit)
    fig.suptitle(title)
    save(fig, name)
    return f_t, f_s


# ================================================================ c. baseline methods and their accuracy
def baseline_methods(train, test_index, m=None):
    """Forecasts for the test periods and fitted values on the training data (Lectures 6 and 7).

    mean            forecast = (y_1 + ... + y_T) / T         fitted ŷ_t = the same mean
    naive           forecast = y_T                           fitted ŷ_t = y_t-1
    seasonal naive  forecast = y_T+h-m(k+1), k = (h-1) // m  fitted ŷ_t = y_t-m     (seasonal series only)
                    (the last observed season, repeated)
    drift           forecast = y_T + h (y_T - y_1) / (T-1)   fitted ŷ_t = y_t-1 + (y_T - y_1) / (T-1)
    Returns two tables with one column per method: forecasts (one row per test period)
    and fitted values (one row per training period, empty where there is no previous value).
    """
    y = train.to_numpy()
    T = len(y)
    h = np.arange(1, len(test_index) + 1)  # forecast horizon 1, 2, ..., length of the test set
    slope = (y[-1] - y[0]) / (T - 1)
    forecasts = {"mean": np.full(len(h), y.mean()), "naive": np.full(len(h), y[-1])}
    fitted = {"mean": pd.Series(y.mean(), index=train.index), "naive": train.shift(1)}
    if m is not None:
        forecasts["seasonal naive"] = y[T - m + (h - 1) % m]
        fitted["seasonal naive"] = train.shift(m)
    forecasts["drift"] = y[-1] + h * slope
    fitted["drift"] = train.shift(1) + slope
    return pd.DataFrame(forecasts, index=test_index), pd.DataFrame(fitted)


def accuracy(test, forecast, train, m=None):
    """Accuracy of one forecast on the test set. Forecast error e = y - ŷ.

    Scale dependent (same unit as the data):  RMSE = √mean(e²),  MAE = mean(|e|)
    Scale independent:  MAPE = mean(|100 · e / y|), in %
                        MASE = MAE / (mean |y_t - y_t-1| on the training data): the test MAE divided by the
                        training MAE of the one-step naive method. For a seasonal series the seasonal naive
                        method is used instead: mean |y_t - y_t-m|. MASE < 1 = better than that simple method.
    """
    e = test - forecast
    scale = train.diff(m if m is not None else 1).abs().mean()
    return {"RMSE": np.sqrt((e ** 2).mean()), "MAE": e.abs().mean(),
            "MAPE": (100 * e / test).abs().mean(), "MASE": e.abs().mean() / scale}


def label_line_ends(ax, forecasts):
    """Write each method's name at the right end of its forecast line, without overlaps."""
    low, high = ax.get_ylim()
    gap = 0.07 * (high - low)
    placed = []
    for value, method in sorted((forecasts[c].iloc[-1], c) for c in forecasts):
        y = value if not placed else max(value, placed[-1] + gap)
        placed.append(y)
        ax.text(forecasts.index[-1], y, "  " + method, va="center", fontsize=8, color=INK)


def forecast_plot(train, test, forecasts, title, unit, name):
    """Top: the whole series with the forecasts. Bottom: zoom on the test set (and the end of the training set)."""
    fig, (ax_all, ax_zoom) = plt.subplots(2, 1, figsize=(9, 7.4), layout="constrained")
    data = pd.concat([train, test])
    zoom_start = train.index[-2 * len(test)]
    for ax, start in [(ax_all, data.index[0]), (ax_zoom, zoom_start)]:
        ax.axvspan(test.index[0], test.index[-1], color="#f2f2f2", zorder=0)
        ax.plot(data[start:], color="black", linewidth=1, label="data")
        for method in forecasts:
            ax.plot(forecasts[method], color=METHOD_COLORS[method], linewidth=2, label=method)
        ax.set_ylabel(unit)
        ax.text(test.index[0], 1.0, " test set", transform=ax.get_xaxis_transform(), va="top", fontsize=8, color=INK)
    ax_all.set_title(title)
    ax_all.legend(fontsize=8, loc="upper left")
    ax_zoom.set_title("zoom on the test set")
    label_line_ends(ax_zoom, forecasts)
    ax_zoom.set_xlim(right=test.index[-1] + (test.index[-1] - zoom_start) * 0.15)  # room for the labels
    save(fig, name)


# ================================================================ d. residual diagnostics
def residual_plot(residuals, method, m, lags, tick_every, lag_unit, title, unit, name):
    """Lecture 7 residual check (gg_tsresiduals): residuals over time, their ACF, their histogram,
    plus the mean of the residuals and a Ljung-Box test.

    Ljung-Box: Q* = T (T + 2) Σ_{k=1..l} r_k² / (T - k), with l = 10 for non-seasonal data and l = 2m for
    seasonal data (but at most T/5). Null hypothesis: the residuals are white noise (no autocorrelation).
    p ≥ 0.05: no evidence of autocorrelation, the residuals look like white noise.
    p < 0.05: the residuals are autocorrelated, the method missed some pattern.
    """
    res = residuals.dropna()
    lag = min(2 * m if m is not None else 10, len(res) // 5)
    test = acorr_ljungbox(res, lags=[lag])
    q, p = test["lb_stat"].iloc[0], test["lb_pvalue"].iloc[0]
    p_text = "p < 0.001" if p < 0.001 else f"p = {p:.3f}"
    verdict = "white noise" if p >= 0.05 else "not white noise"

    color = METHOD_COLORS[method]
    fig, axes = plt.subplot_mosaic([["time", "time"], ["acf", "hist"]], figsize=(10, 6.6), layout="constrained")
    axes["time"].plot(res, color=color, linewidth=1)
    axes["time"].axhline(0, color="black", linewidth=0.8)
    axes["time"].set_ylabel(unit)
    axes["time"].set_title(f"residuals $e_t = y_t - \\hat{{y}}_t$ over time  (mean = {res.mean():.2f})")
    limit = max(0.5, np.abs(acf_values(res, lags)).max() + 0.1)  # so that no bar is cut off
    acf_plot(axes["acf"], res, lags, tick_every, lag_unit, title="ACF of the residuals", ylim=(-limit, limit))
    axes["hist"].hist(res, bins=20, color=color, edgecolor="white")
    axes["hist"].set_xlabel(f"residual ({unit})")
    axes["hist"].set_ylabel("count")
    axes["hist"].set_title("histogram of the residuals")
    fig.suptitle(f"{title}\nLjung-Box test, l = {lag}:  Q* = {q:.1f},  {p_text}  →  {verdict}")
    save(fig, name)
    return {"mean": res.mean(), "lag": lag, "Q*": q, "p": p}


# ================================================================ e. fitted values
def fitted_plot(train, fitted, method, zoom, zoom_unit, title, unit, name):
    """The training data with the fitted values ŷ_t of the best method (whole training set + zoom on its end)."""
    color = METHOD_COLORS[method]
    fig, axes = plt.subplots(2, 1, figsize=(9, 6.6), layout="constrained")
    for ax, start in [(axes[0], train.index[0]), (axes[1], train.index[-zoom])]:
        ax.plot(train[start:], color="black", linewidth=1, marker="o", markersize=2.5 if ax is axes[1] else 0,
                label="training data $y_t$")
        ax.plot(fitted[start:], color=color, linewidth=1.8, label=f"fitted values $\\hat{{y}}_t$ ({method})")
        ax.set_ylabel(unit)
    axes[0].set_title(title)
    axes[0].legend(fontsize=8, loc="upper left")
    axes[1].set_title(f"zoom on the last {zoom} {zoom_unit} of the training set")
    save(fig, name)


# ================================================================ steps a-e for one series
def analyse(y, number, short, title, unit, m, trend_window, test_size, lags, tick_every, lag_unit):
    print(f"\n{'=' * 100}\n{number}. {title}   ({len(y)} observations, {y.index[0].date()} to {y.index[-1].date()})")

    # a. autocorrelation features
    features = features_plot(y, m, lag_unit, f"{title}: ACF of the data and of its differences (lags 1-10)",
                             f"{number}a_{short}_features")
    print("a. autocorrelation features:", {k: round(float(v), 3) for k, v in features.items()})

    # b. strength of the trend (and of the seasonality)
    f_t, f_s = strength_plot(y, m, trend_window, f"{title}: components used for the strength features",
                             unit, f"{number}b_{short}_strength")
    print(f"b. trend strength F_T = {f_t:.3f}" + (f",  seasonal strength F_S = {f_s:.3f}" if m else ""))

    # c. train/test split: the test set is the last `test_size` observations
    train, test = y[:-test_size], y[-test_size:]
    print(f"c. training set {train.index[0].date()} to {train.index[-1].date()} ({len(train)}),"
          f" test set {test.index[0].date()} to {test.index[-1].date()} ({len(test)}, {len(test) / len(y):.0%})")
    forecasts, fitted = baseline_methods(train, test.index, m)
    table = pd.DataFrame({method: accuracy(test, forecasts[method], train, m) for method in forecasts}).T
    best = table["MASE"].idxmin()  # MASE is scale independent; the other measures are printed to check they agree
    print(table.round(3).to_string())
    print("   lowest value of each measure:", table.idxmin().to_dict(), "  ->  best method:", best)
    print(f"   training: mean = {train.mean():.2f}, last value y_T = {train.iloc[-1]:.2f},"
          f" drift slope = {(train.iloc[-1] - train.iloc[0]) / (len(train) - 1):.3f} {unit} per period;"
          f" test mean = {test.mean():.2f}")
    forecast_plot(train, test, forecasts, f"{title}: baseline forecasts for the test set", unit,
                  f"{number}c_{short}_forecasts")

    # d. residuals of the best method (on the training set)
    residuals = train - fitted[best]
    lb = residual_plot(residuals, best, m, lags, tick_every, lag_unit,
                       f"{title}: residuals of the {best} method (training set)", unit, f"{number}d_{short}_residuals")
    print(f"d. {best} residuals: mean = {lb['mean']:.3f}, std = {residuals.std():.3f},"
          f" Ljung-Box l = {lb['lag']}: Q* = {lb['Q*']:.2f}, p = {lb['p']:.4f}")
    print("   residual ACF r1..r12:", acf_values(residuals, 12).round(2))

    # e. fitted values of the best method
    fitted_plot(train, fitted[best], best, test_size, lag_unit,
                f"{title}: training data and fitted values ({best} method)", unit, f"{number}e_{short}_fitted")
    return features, (f_t, f_s), table, best


# ================================================================ load the data (same files as Assignment 3)
nvda = pd.read_csv("01_nvda_weekly.csv", parse_dates=["date"], index_col="date")
market = pd.read_csv("02_sp500_vix_monthly.csv", parse_dates=["date"], index_col="date")
gdp_file = pd.read_csv("03_euro_area_real_gdp_nsa_quarterly.csv", parse_dates=["date"], index_col="date")

price = nvda["nvda_adjusted_close_usd"]
vix = market["vix_mean_close"]
gdp = gdp_file["real_gdp_index"]

# Trend window for the non-seasonal series: about two years, the trend window STL uses by default for a
# yearly season (101 weeks for weekly data, 23 months for monthly data, 9 quarters for quarterly data).
# Test sets: whole years, about 20% of the data (see the report for GDP).
results = {
    "NVIDIA": analyse(price, 1, "nvda", "NVIDIA weekly adjusted close", "USD", m=None, trend_window=101,
                      test_size=52, lags=52, tick_every=13, lag_unit="weeks"),
    "VIX": analyse(vix, 2, "vix", "VIX monthly mean", "index points", m=None, trend_window=23,
                   test_size=24, lags=24, tick_every=6, lag_unit="months"),
    "GDP": analyse(gdp, 3, "gdp", "Euro-area real GDP (NSA)", "index points", m=4, trend_window=None,
                   test_size=16, lags=20, tick_every=4, lag_unit="quarters"),
}

# ================================================================ summary tables
print(f"\n{'=' * 100}\nSummary")
print("Autocorrelation features:")
print(pd.DataFrame({name: r[0] for name, r in results.items()}).round(3).to_string())
print("Strength:", {name: tuple(None if v is None else round(float(v), 3) for v in r[1]) for name, r in results.items()})
print("Best methods:", {name: r[3] for name, r in results.items()})

# ================================================================ checks quoted in the report
print("\nChecks quoted in the report")
_, _, _, _, gdp_remainder = strength(gdp, 4)
print("GDP     STL remainder 2020 Q1-Q3:", gdp_remainder["2020-01-01":"2020-07-01"].round(1).tolist())
stl_plain = STL(gdp, period=4).fit()  # not robust: COVID is partly pushed into the trend and seasonal components
print("GDP     non-robust STL: F_T = %.3f, F_S = %.3f" % (
    1 - stl_plain.resid.var() / (stl_plain.trend + stl_plain.resid).var(),
    1 - stl_plain.resid.var() / (stl_plain.seasonal + stl_plain.resid).var()))
for window in [53, 101, 157]:
    print(f"NVIDIA  F_T with a LOESS window of {window} weeks: {strength(price, None, window)[0]:.3f}")
for window in [13, 23, 37]:
    print(f"VIX     F_T with a LOESS window of {window} months: {strength(vix, None, window)[0]:.3f}")
covid_split = gdp[: int(0.8 * len(gdp))]
print("GDP     an exact 80/20 split would end the training set on", covid_split.index[-1].date(),
      "with y_T =", covid_split.iloc[-1])

nvda_drift_res = price[:-52].diff() - (price.iloc[-53] - price.iloc[0]) / (len(price) - 53)
print("NVIDIA  drift residuals, std per year:", nvda_drift_res.groupby(nvda_drift_res.index.year).std().round(1).to_dict())
vix_naive_res = vix[:-24].diff()
print("VIX     naive residuals, largest:", vix_naive_res.idxmax().date(), round(vix_naive_res.max(), 1),
      " smallest:", vix_naive_res.idxmin().date(), round(vix_naive_res.min(), 1))
gdp_train, gdp_test = gdp[:-16], gdp[-16:]
gdp_drift_res = gdp_train.diff() - (gdp_train.iloc[-1] - gdp_train.iloc[0]) / (len(gdp_train) - 1)
print("GDP     drift residuals, average per quarter:",
      gdp_drift_res.groupby(gdp_drift_res.index.quarter).mean().round(2).to_dict())
gdp_forecasts, _ = baseline_methods(gdp_train, gdp_test.index, 4)
print("GDP     mean forecast error y - ŷ on the test set:", (gdp_test.to_numpy()[:, None] - gdp_forecasts).mean().round(2).to_dict())
print("GDP     seasonal naive forecast (repeats 2021 Q3-2022 Q2):", gdp_forecasts["seasonal naive"].iloc[:4].round(1).tolist())

print("\nOther splits (not used): best method by MASE and by RMSE")
for name, y, m, sizes in [("NVIDIA", price, None, [63, 104]), ("VIX", vix, None, [22, 36]), ("GDP", gdp, 4, [20, 24])]:
    for size in sizes:
        train, test = y[:-size], y[-size:]
        forecasts, _ = baseline_methods(train, test.index, m)
        table = pd.DataFrame({method: accuracy(test, forecasts[method], train, m) for method in forecasts}).T
        print(f"  {name:6s} test = last {size:3d}: MASE -> {table['MASE'].idxmin():14s} RMSE -> {table['RMSE'].idxmin():14s}"
              f" (MASE: {table['MASE'].round(2).to_dict()})")
