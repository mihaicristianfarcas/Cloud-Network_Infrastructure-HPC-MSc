use objc2::rc::Retained;
use objc2_core_wlan::{CWChannel, CWChannelBand, CWChannelWidth, CWInterface, CWWiFiClient};

pub struct Radio {
    interface: Retained<CWInterface>,
    channels: Vec<Retained<CWChannel>>,
}

impl Radio {
    pub fn open() -> Option<Radio> {
        unsafe {
            let interface = CWWiFiClient::sharedWiFiClient().interface()?;
            let channels = interface.supportedWLANChannels().map(|set| set.to_vec()).unwrap_or_default();
            Some(Radio { interface, channels })
        }
    }

    pub fn name(&self) -> Option<String> {
        unsafe { self.interface.interfaceName().map(|n| n.to_string()) }
    }

    pub fn disassociate(&self) {
        unsafe { self.interface.disassociate() }
    }

    pub fn power_cycle(&self) -> Result<(), String> {
        unsafe {
            self.interface.setPower_error(false).map_err(|e| format!("CoreWLAN error {}", e.code()))?;
            self.interface.setPower_error(true).map_err(|e| format!("CoreWLAN error {}", e.code()))
        }
    }

    pub fn set_channel(&self, number: u8) -> Result<(), String> {
        let band = if number <= 14 { CWChannelBand::Band2GHz } else { CWChannelBand::Band5GHz };
        let channel = self
            .channels
            .iter()
            .find(|c| unsafe {
                c.channelNumber() == number as isize && c.channelBand() == band && c.channelWidth() == CWChannelWidth::Width20MHz
            })
            .ok_or_else(|| format!("channel {number} is not supported by this adapter"))?;
        unsafe { self.interface.setWLANChannel_error(channel) }.map_err(|e| format!("CoreWLAN error {}", e.code()))
    }
}
