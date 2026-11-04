"""Assignment 3: autocorrelation, stationarity, decomposition and moving averages.

Run from this folder:  python analysis.py
It reads the three CSV files, prints the KPSS test results and saves every plot in figures/.

One series per dataset (for the two multivariate datasets one variable is enough):
  1. NVIDIA weekly adjusted close price           (from the NVIDIA price + volume dataset)
  2. VIX monthly mean close                       (from the S&P 500 + VIX dataset)
  3. Euro-area real GDP, not seasonally adjusted  (quarterly, the seasonal series)

What is done (as the assignment asks):
  - an ACF plot and a KPSS test for every series
  - if a series is not stationary: the smallest transformation that makes it stationary,
    checked again with KPSS and an ACF plot
  - classical and STL decomposition of the seasonal series (GDP) + the ACF of both remainders
  - a moving average (MA) of a suitable order, plotted over every series
"""

import warnings
from pathlib import Path

import matplotlib.pyplot as plt
import numpy as np
import pandas as pd
from statsmodels.tsa.seasonal import STL, seasonal_decompose
from statsmodels.tsa.stattools import acf, kpss

Path("figures").mkdir(exist_ok=True)

# ---------------------------------------------------------------- style (same as assignment 2)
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
BLUE = "#2a78d6"    # the data, and the classical decomposition
ORANGE = "#eb6834"  # the moving average, and the STL decomposition
GREY = "#8c8c8c"    # significance bounds in the ACF plots


def save(fig, name):
    fig.savefig(f"figures/{name}.png", dpi=150)
    plt.close(fig)
    print(f"saved figures/{name}.png")


# ---------------------------------------------------------------- helpers
def kpss_test(series, name):
    """KPSS test. The null hypothesis H0 is: the series IS stationary.

    p < 0.05  -> reject H0 -> the series is NOT stationary.
    p >= 0.05 -> no evidence against H0 -> we treat the series as stationary.
    statsmodels reads the p-value from a table that only goes from 0.01 to 0.10,
    so 0.01 means "0.01 or less" and 0.10 means "0.10 or more".
    Prints the result and returns a short text for the plot title.
    """
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")  # statsmodels warns when p is outside its table
        statistic, p, _, _ = kpss(series.dropna(), regression="c", nlags="auto")
    if p <= 0.01:
        p_text = "p ≤ 0.01"
    elif p >= 0.10:
        p_text = "p ≥ 0.10"
    else:
        p_text = f"p = {p:.2f}"
    verdict = "stationary" if p >= 0.05 else "not stationary"
    print(f"KPSS  {name:48s} statistic = {statistic:5.3f}   {p_text:9s} -> {verdict}")
    return f"KPSS statistic {statistic:.2f}, {p_text}  →  {verdict}"


def acf_plot(ax, series, lags, tick_every, lag_unit, title="ACF", ylim=(-1, 1)):
    """Autocorrelation r_k for the lags k = 1..lags, one vertical bar per lag.

    r_k = correlation between the series and itself k periods earlier.
    The grey dashed lines are at ±1.96/√T (T = number of observations): a bar that stays
    between them is not significantly different from 0 (no real correlation at that lag).
    """
    values = series.dropna()
    r = acf(values, nlags=lags)[1:]  # acf() starts at lag 0, which is always 1: skip it
    bound = 1.96 / np.sqrt(len(values))
    ax.vlines(np.arange(1, lags + 1), 0, r, color=BLUE, linewidth=2)
    ax.axhline(0, color="black", linewidth=0.8)
    ax.axhline(bound, color=GREY, linestyle="--", linewidth=1)
    ax.axhline(-bound, color=GREY, linestyle="--", linewidth=1)
    ax.set_xticks(np.arange(tick_every, lags + 1, tick_every))
    ax.set_xlim(0, lags + 1)
    ax.set_ylim(*ylim)
    ax.set_xlabel(f"lag k ({lag_unit})")
    ax.set_ylabel("autocorrelation $r_k$")
    ax.set_title(title)


def line_and_acf(rows, lags, tick_every, lag_unit, name):
    """One row per series: the series on the left, its ACF on the right.

    rows = list of (series, title, unit). The KPSS result goes into the title of each line plot.
    """
    fig, axes = plt.subplots(len(rows), 2, figsize=(10, 3.4 * len(rows)), width_ratios=[1.7, 1],
                             layout="constrained", squeeze=False)
    for (series, title, unit), (ax_line, ax_acf) in zip(rows, axes):
        ax_line.plot(series, color=BLUE, linewidth=1.2)
        if series.min() < 0:  # differenced series: show where zero is
            ax_line.axhline(0, color="black", linewidth=0.8)
        ax_line.set_ylabel(unit)
        ax_line.set_title(f"{title}\n{kpss_test(series, title)}")
        acf_plot(ax_acf, series, lags, tick_every, lag_unit, title=f"ACF ({lags} lags)")
    save(fig, name)


def moving_average(series, m):
    """Centred moving average of order m.

    Odd m: the average of the m values centred on time t (m-MA).
    Even m: an m-MA followed by a 2-MA (a "2×m-MA"), which puts the result back in the
    centre of the window. For quarterly data the 2×4-MA averages exactly one year,
    so it removes the seasonality and keeps only the trend-cycle.
    """
    if m % 2 == 1:
        return series.rolling(m, center=True).mean()
    return series.rolling(m).mean().rolling(2).mean().shift(-(m // 2))


def ma_plot(series, m, ma_label, title, unit, name):
    """The original data with its moving average on top."""
    fig, ax = plt.subplots(figsize=(9, 3.8), layout="constrained")
    ax.plot(series, color=BLUE, linewidth=1, label="data")
    ax.plot(moving_average(series, m), color=ORANGE, linewidth=2, label=ma_label)
    ax.set_ylabel(unit)
    ax.set_title(title)
    ax.legend(fontsize=8)
    save(fig, name)


def decomposition_plot(data, trend, seasonal, remainder, title, color, seasonal_ylim, remainder_ylim, name):
    """Four panels: data = trend + seasonal + remainder (additive decomposition)."""
    fig, axes = plt.subplots(4, 1, figsize=(9, 8), sharex=True, layout="constrained")
    axes[0].plot(data, color="black", linewidth=1)
    axes[0].set_title("data")
    axes[1].plot(trend, color=color, linewidth=1.5)
    axes[1].set_title("trend-cycle")
    axes[2].plot(seasonal, color=color, linewidth=1)
    axes[2].set_ylim(*seasonal_ylim)
    axes[2].set_title("seasonal")
    axes[3].vlines(remainder.index, 0, remainder, color=color, linewidth=1.5)
    axes[3].axhline(0, color="black", linewidth=0.8)
    axes[3].set_ylim(*remainder_ylim)
    axes[3].set_title("remainder")
    for ax in axes:
        ax.set_ylabel("index points")
    fig.suptitle(title)
    save(fig, name)


# ---------------------------------------------------------------- load the data
nvda = pd.read_csv("01_nvda_weekly.csv", parse_dates=["date"], index_col="date")
market = pd.read_csv("02_sp500_vix_monthly.csv", parse_dates=["date"], index_col="date")
gdp_file = pd.read_csv("03_euro_area_real_gdp_nsa_quarterly.csv", parse_dates=["date"], index_col="date")

price = nvda["nvda_adjusted_close_usd"]
vix = market["vix_mean_close"]
gdp = gdp_file["real_gdp_index"]


# ================================================================ 1. NVIDIA price (weekly)
# 1a. The original series: ACF + KPSS. 52 lags = one year of weeks.
line_and_acf([(price, "NVIDIA weekly adjusted close price", "USD")],
             lags=52, tick_every=13, lag_unit="weeks", name="1a_nvda_acf")

# 1b. Make it stationary, trying the smallest step first:
#     (1) only a first difference: price this week minus price last week;
#     (2) a log, then a first difference: 100 * (log p_t - log p_t-1) ≈ the weekly % change.
price_diff = price.diff()
price_log_diff = 100 * np.log(price).diff()
line_and_acf([(price_diff, "Step 1: first difference of the price", "USD"),
              (price_log_diff, "Step 2: first difference of log(price), × 100", "≈ % change per week")],
             lags=52, tick_every=13, lag_unit="weeks", name="1b_nvda_stationary")

# 1c. Moving average: 13 weeks = one quarter of a year.
ma_plot(price, 13, "13-week MA (one quarter)", "NVIDIA weekly adjusted close with a 13-week moving average",
        "USD", "1c_nvda_ma")


# ================================================================ 2. VIX (monthly mean)
# 2a. The original series: ACF + KPSS. 24 lags = two years of months.
#     KPSS says stationary, so no transformation is needed.
line_and_acf([(vix, "VIX monthly mean close", "index points")],
             lags=24, tick_every=6, lag_unit="months", name="2a_vix_acf")

# Only for comparison, no plot: the other main variable of this dataset (S&P 500) behaves like NVIDIA.
kpss_test(market["sp500_mean_close"], "S&P 500 monthly mean (not used further)")
kpss_test(market["sp500_mean_close"].diff(), "S&P 500 first difference (not used further)")

# 2b. Moving average: 5 months, so a spike of 1-2 months is smoothed out.
ma_plot(vix, 5, "5-month MA", "VIX monthly mean with a 5-month moving average", "index points", "2b_vix_ma")


# ================================================================ 3. Euro-area real GDP, not seasonally adjusted (quarterly)
# 3a. The original series: ACF + KPSS. 20 lags = five years of quarters.
line_and_acf([(gdp, "Euro-area real GDP index, not seasonally adjusted (2020 = 100)", "index points")],
             lags=20, tick_every=4, lag_unit="quarters", name="3a_gdp_acf")

# 3b. Two candidates, each with a single transformation:
#     first difference      y_t - y_t-1  (removes the trend)
#     seasonal difference   y_t - y_t-4  (same quarter one year earlier: removes the trend AND the seasonality)
line_and_acf([(gdp.diff(), "Option A: first difference (vs. previous quarter)", "index points"),
              (gdp.diff(4), "Option B: seasonal difference (vs. same quarter a year earlier)", "index points")],
             lags=20, tick_every=4, lag_unit="quarters", name="3b_gdp_stationary")

# 3c. Classical decomposition. Additive, because the seasonal swing stays about the same size
#     (about 5 index points from Q1 to Q4) while the level grows from 74 to 115.
#     Trend = 2x4-MA, seasonal = average detrended value of each quarter (the same every year).
classical = seasonal_decompose(gdp, model="additive", period=4)

# 3d. STL decomposition. robust=True: single unusual quarters (2020 Q2, COVID-19) are put into the
#     remainder instead of bending the trend and seasonal components.
stl = STL(gdp, period=4, robust=True).fit()

# Same y-axis for both figures, so the components can be compared directly.
seasonal_ylim = (-3, 3)
remainder_ylim = (-13, 4)
decomposition_plot(gdp, classical.trend, classical.seasonal, classical.resid,
                   "Euro-area real GDP: classical additive decomposition", BLUE,
                   seasonal_ylim, remainder_ylim, "3c_gdp_classical")
decomposition_plot(gdp, stl.trend, stl.seasonal, stl.resid,
                   "Euro-area real GDP: STL decomposition (robust)", ORANGE,
                   seasonal_ylim, remainder_ylim, "3d_gdp_stl")

# 3e. Comparison of the two decompositions, component by component.
fig, axes = plt.subplot_mosaic([["trend"] * 4, ["Q1", "Q2", "Q3", "Q4"], ["remainder"] * 4],
                               figsize=(10, 9), height_ratios=[1.2, 1, 1], layout="constrained")
ax = axes["trend"]
ax.plot(gdp, color="#c4c4c4", linewidth=1, label="data")
ax.plot(classical.trend, color=BLUE, linewidth=1.5, label="classical")
ax.plot(stl.trend, color=ORANGE, linewidth=1.5, label="STL")
ax.set_title("trend-cycle")
ax.legend(fontsize=8)
for q in [1, 2, 3, 4]:  # seasonal effect of each quarter, year after year
    ax = axes[f"Q{q}"]
    in_q = gdp.index.quarter == q
    ax.plot(classical.seasonal[in_q], color=BLUE, linewidth=1.5)
    ax.plot(stl.seasonal[in_q], color=ORANGE, linewidth=1.5)
    ax.set_ylim(*seasonal_ylim)
    ax.set_title(f"seasonal effect of Q{q}")
    ax.tick_params(axis="x", labelrotation=45)
ax = axes["remainder"]
ax.axhline(0, color="black", linewidth=0.8)
ax.plot(classical.resid, color=BLUE, linewidth=1.2, label="classical")
ax.plot(stl.resid, color=ORANGE, linewidth=1.2, label="STL")
ax.set_title("remainder")
ax.legend(fontsize=8)
fig.suptitle("Euro-area real GDP: classical (blue) vs. STL (orange) decomposition")
save(fig, "3e_gdp_compare")

# 3f. Autocorrelation of the two remainders (16 lags = four years).
fig, (ax1, ax2) = plt.subplots(1, 2, figsize=(10, 3.6), sharey=True, layout="constrained")
acf_plot(ax1, classical.resid, 16, 4, "quarters", title="ACF of the classical remainder", ylim=(-0.5, 0.5))
acf_plot(ax2, stl.resid, 16, 4, "quarters", title="ACF of the STL remainder", ylim=(-0.5, 0.5))
save(fig, "3f_gdp_remainder_acf")

# 3g. Moving average: 2x4-MA, one full year of quarters, so the seasonality cancels out.
ma_plot(gdp, 4, "2×4-MA (one year)", "Euro-area real GDP with a 2×4 moving average (trend-cycle)",
        "index points", "3g_gdp_ma")


# ================================================================ numbers quoted in the report
print("\nNumbers quoted in the report")
print("NVIDIA  ACF r1, r13, r26, r52:", acf(price, nlags=52)[[1, 13, 26, 52]].round(2))
print("NVIDIA  std of the weekly change 2021 / 2025, USD:",
      round(price_diff["2021"].std(), 2), round(price_diff["2025"].std(), 2),
      "  log difference (%):", round(price_log_diff["2021"].std(), 1), round(price_log_diff["2025"].std(), 1))
print("VIX     ACF r1..r12:", acf(vix, nlags=12)[1:].round(2))
vix_ma = moving_average(vix, 5)
print("VIX     5-month MA, lowest and highest per year:")
print(vix_ma.groupby(vix_ma.index.year).agg(["min", "max"]).round(1).T.to_string())
print("GDP     ACF r1..r12:", acf(gdp, nlags=12)[1:].round(2))
q1 = gdp[gdp.index.quarter == 1].set_axis(gdp.index.year[gdp.index.quarter == 1])
q4 = gdp[gdp.index.quarter == 4].set_axis(gdp.index.year[gdp.index.quarter == 4])
swing = (q4 - q1).dropna()  # Q4 minus Q1 of the same year
print("GDP     Q4 - Q1 swing, average 1997-2000 / 2022-2025:",
      round(swing.loc[1997:2000].mean(), 1), round(swing.loc[2022:2025].mean(), 1))
print("GDP     first difference, average per quarter:",
      gdp.diff().groupby(gdp.index.quarter).mean().round(1).to_dict())
print("GDP     seasonal difference, average:", round(gdp.diff(4).mean(), 2))
print("GDP     classical seasonal effect of Q1..Q4:",
      classical.seasonal.groupby(gdp.index.quarter).first().round(2).tolist())
print("GDP     lowest trend value in 2020: classical", round(classical.trend["2020"].min(), 1),
      " STL", round(stl.trend["2020"].min(), 1))
print("GDP     remainder around COVID (2019 Q4 to 2020 Q3):")
print("          classical", classical.resid["2019-10-01":"2020-07-01"].round(1).tolist())
print("          STL      ", stl.resid["2019-10-01":"2020-07-01"].round(1).tolist())
print("GDP     remainder ACF, lags 1-8:")
print("          classical", acf(classical.resid.dropna(), nlags=8)[1:].round(2))
print("          STL      ", acf(stl.resid, nlags=8)[1:].round(2))
before_covid = slice(None, "2019-07-01")  # check: the same remainders, only the quarters up to 2019 Q3
print("GDP     remainder ACF up to 2019 Q3, lags 1-4:")
print("          classical", acf(classical.resid[before_covid].dropna(), nlags=4)[1:].round(2))
print("          STL      ", acf(stl.resid[before_covid], nlags=4)[1:].round(2))
