//! Pure state reducers for UPower battery and power-profiles-daemon updates.

use splinter_ipc::schema::power::{
    PowerBattery, PowerBatteryState, PowerProfile, PowerProfileItem,
};

/// Partial update of UPower `org.freedesktop.UPower.Device` properties.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct BatteryProperties {
    /// UPower `State` enum value.
    pub state: Option<u32>,
    /// UPower `Percentage` value from `0` to `100`.
    pub percentage: Option<f64>,
    /// UPower `EnergyRate` value in watts.
    pub energy_rate: Option<f64>,
    /// UPower `TimeToEmpty` estimate in seconds.
    pub time_to_empty: Option<i64>,
    /// UPower `TimeToFull` estimate in seconds.
    pub time_to_full: Option<i64>,
    /// UPower `IsPresent` flag.
    pub is_present: Option<bool>,
    /// UPower `Type` enum value (`0` means unknown).
    pub device_type: Option<u32>,
}

/// Stateful reducer for `power.battery` snapshots.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BatteryReducer {
    is_present: Option<bool>,
    device_type: Option<u32>,
    state: Option<PowerBatteryState>,
    percent: Option<f64>,
    rate_w: Option<f64>,
    time_to_empty: i64,
    time_to_full: i64,
    on_battery: bool,
}

impl BatteryReducer {
    /// Creates a new battery reducer with no battery present.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a partial battery property update and optional `on_battery` flag, returning whether the snapshot changed.
    pub fn update(&mut self, props: &BatteryProperties, on_battery: Option<bool>) -> bool {
        let before = self.snapshot();

        if let Some(raw_state) = props.state {
            self.state = Some(battery_state_from_upower(raw_state));
        }
        if let Some(percentage) = props.percentage {
            self.percent = normalized_percent(percentage);
        }
        if let Some(rate) = props.energy_rate {
            self.rate_w = finite_or_none(rate);
        }
        if let Some(time_to_empty) = props.time_to_empty {
            self.time_to_empty = time_to_empty;
        }
        if let Some(time_to_full) = props.time_to_full {
            self.time_to_full = time_to_full;
        }
        if let Some(is_present) = props.is_present {
            self.is_present = Some(is_present);
        }
        if let Some(device_type) = props.device_type {
            self.device_type = Some(device_type);
        }
        if let Some(on_battery) = on_battery {
            self.on_battery = on_battery;
        }

        self.snapshot() != before
    }

    /// Updates whether the system is running on battery, returning whether the snapshot changed.
    pub fn set_on_battery(&mut self, on_battery: bool) -> bool {
        if self.on_battery == on_battery {
            return false;
        }
        self.on_battery = on_battery;
        true
    }

    /// Returns the current `power.battery` payload.
    pub fn snapshot(&self) -> PowerBattery {
        let present = self.is_present.unwrap_or(false) && self.device_type != Some(0);
        if !present {
            return PowerBattery {
                present: false,
                state: PowerBatteryState::Unknown,
                percent: None,
                time_to: None,
                rate_w: None,
                on_battery: self.on_battery,
            };
        }

        let state = self.state.unwrap_or(PowerBatteryState::Unknown);
        PowerBattery {
            present: true,
            state,
            percent: self.percent,
            time_to: choose_time_to(state, self.time_to_empty, self.time_to_full),
            rate_w: self.rate_w,
            on_battery: self.on_battery,
        }
    }
}

/// Maps a UPower `Device.State` integer to [`PowerBatteryState`].
pub fn battery_state_from_upower(raw: u32) -> PowerBatteryState {
    match raw {
        1 => PowerBatteryState::Charging,
        2 => PowerBatteryState::Discharging,
        3 => PowerBatteryState::Empty,
        4 => PowerBatteryState::Full,
        5 => PowerBatteryState::PendingCharge,
        6 => PowerBatteryState::PendingDischarge,
        _ => PowerBatteryState::Unknown,
    }
}

/// Normalizes a UPower percentage (`0..=100`) to `0.0..=1.0`, returning `None` for non-finite values.
pub fn normalized_percent(upower_percentage: f64) -> Option<f64> {
    if !upower_percentage.is_finite() {
        return None;
    }
    Some((upower_percentage / 100.0).clamp(0.0, 1.0))
}

/// Chooses the positive time estimate matching `state`, or `None` when not applicable.
pub fn choose_time_to(
    state: PowerBatteryState,
    time_to_empty: i64,
    time_to_full: i64,
) -> Option<i64> {
    match state {
        PowerBatteryState::Discharging => (time_to_empty > 0).then_some(time_to_empty),
        PowerBatteryState::Charging | PowerBatteryState::PendingCharge => {
            (time_to_full > 0).then_some(time_to_full)
        }
        PowerBatteryState::Unknown
        | PowerBatteryState::Empty
        | PowerBatteryState::Full
        | PowerBatteryState::PendingDischarge => None,
    }
}

fn finite_or_none(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

/// Decoded entry from `org.freedesktop.UPower.PowerProfiles.Profiles`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileEntry {
    /// Profile identifier (for example `"balanced"`).
    pub profile: Option<String>,
    /// Backend driver providing the profile.
    pub driver: Option<String>,
}

/// Partial update of `org.freedesktop.UPower.PowerProfiles` properties.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileProperties {
    /// Active profile name (`ActiveProfile`).
    pub active_profile: Option<String>,
    /// Available profiles list (`Profiles`).
    pub profiles: Option<Vec<ProfileEntry>>,
}

/// Stateful reducer for `power.profile` snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileReducer {
    state: PowerProfile,
}

impl Default for ProfileReducer {
    fn default() -> Self {
        Self {
            state: PowerProfile {
                active: None,
                profiles: Vec::new(),
            },
        }
    }
}

impl ProfileReducer {
    /// Creates a new profile reducer representing an unavailable daemon.
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies a partial profile property update, returning whether the snapshot changed.
    pub fn update(&mut self, props: ProfileProperties) -> bool {
        let mut changed = false;

        if let Some(active) = props.active_profile {
            let next_active = Some(active);
            if self.state.active != next_active {
                self.state.active = next_active;
                changed = true;
            }
        }

        if let Some(entries) = props.profiles {
            let next_profiles: Vec<PowerProfileItem> = entries
                .into_iter()
                .map(|entry| PowerProfileItem {
                    profile: entry.profile.unwrap_or_default(),
                    driver: entry.driver.unwrap_or_default(),
                })
                .collect();
            if self.state.profiles != next_profiles {
                self.state.profiles = next_profiles;
                changed = true;
            }
        }

        changed
    }

    /// Resets the state to unavailable (`active: None`, empty `profiles`), returning whether it changed.
    pub fn set_unavailable(&mut self) -> bool {
        if self.state.active.is_none() && self.state.profiles.is_empty() {
            return false;
        }
        self.state.active = None;
        self.state.profiles.clear();
        true
    }

    /// Returns the current `power.profile` payload.
    pub fn snapshot(&self) -> &PowerProfile {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_upower_device_states() {
        assert_eq!(battery_state_from_upower(0), PowerBatteryState::Unknown);
        assert_eq!(battery_state_from_upower(1), PowerBatteryState::Charging);
        assert_eq!(battery_state_from_upower(2), PowerBatteryState::Discharging);
        assert_eq!(battery_state_from_upower(3), PowerBatteryState::Empty);
        assert_eq!(battery_state_from_upower(4), PowerBatteryState::Full);
        assert_eq!(
            battery_state_from_upower(5),
            PowerBatteryState::PendingCharge
        );
        assert_eq!(
            battery_state_from_upower(6),
            PowerBatteryState::PendingDischarge
        );
        assert_eq!(battery_state_from_upower(99), PowerBatteryState::Unknown);
    }

    #[test]
    fn normalizes_upower_percentage() {
        assert_eq!(normalized_percent(-5.0), Some(0.0));
        assert_eq!(normalized_percent(42.5), Some(0.425));
        assert_eq!(normalized_percent(105.0), Some(1.0));
        assert_eq!(normalized_percent(f64::NAN), None);
        assert_eq!(normalized_percent(f64::INFINITY), None);
        assert_eq!(normalized_percent(f64::NEG_INFINITY), None);
    }

    #[test]
    fn chooses_state_appropriate_time_estimate() {
        assert_eq!(
            choose_time_to(PowerBatteryState::Discharging, 120, 300),
            Some(120)
        );
        assert_eq!(
            choose_time_to(PowerBatteryState::Charging, 120, 300),
            Some(300)
        );
        assert_eq!(
            choose_time_to(PowerBatteryState::PendingCharge, 120, 300),
            Some(300)
        );
        assert_eq!(choose_time_to(PowerBatteryState::Full, 120, 300), None);
        assert_eq!(choose_time_to(PowerBatteryState::Discharging, 0, 300), None);
    }

    #[test]
    fn no_battery_when_type_zero_or_not_present() {
        let mut by_type = BatteryReducer::new();
        by_type.update(
            &BatteryProperties {
                is_present: Some(true),
                device_type: Some(0),
                state: Some(2),
                percentage: Some(75.0),
                energy_rate: Some(12.5),
                time_to_empty: Some(3600),
                time_to_full: Some(0),
            },
            Some(false),
        );
        assert_eq!(
            by_type.snapshot(),
            PowerBattery {
                present: false,
                state: PowerBatteryState::Unknown,
                percent: None,
                time_to: None,
                rate_w: None,
                on_battery: false,
            }
        );

        let mut by_absent = BatteryReducer::new();
        by_absent.update(
            &BatteryProperties {
                is_present: Some(false),
                device_type: Some(2),
                state: Some(2),
                percentage: Some(75.0),
                energy_rate: Some(12.5),
                time_to_empty: Some(3600),
                time_to_full: Some(0),
            },
            Some(true),
        );
        assert_eq!(
            by_absent.snapshot(),
            PowerBattery {
                present: false,
                state: PowerBatteryState::Unknown,
                percent: None,
                time_to: None,
                rate_w: None,
                on_battery: true,
            }
        );
    }

    #[test]
    fn battery_presence_does_not_depend_on_property_order() {
        let mut type_then_present = BatteryReducer::new();
        type_then_present.update(
            &BatteryProperties {
                device_type: Some(0),
                state: Some(2),
                percentage: Some(50.0),
                ..Default::default()
            },
            Some(false),
        );
        type_then_present.update(
            &BatteryProperties {
                is_present: Some(true),
                ..Default::default()
            },
            None,
        );

        let mut present_then_type = BatteryReducer::new();
        present_then_type.update(
            &BatteryProperties {
                is_present: Some(true),
                state: Some(2),
                percentage: Some(50.0),
                ..Default::default()
            },
            Some(false),
        );
        present_then_type.update(
            &BatteryProperties {
                device_type: Some(0),
                ..Default::default()
            },
            None,
        );

        assert_eq!(type_then_present.snapshot(), present_then_type.snapshot());
        assert!(!type_then_present.snapshot().present);
    }

    #[test]
    fn partial_battery_update_keeps_old_values_and_reports_changes() {
        let mut reducer = BatteryReducer::new();
        let changed = reducer.update(
            &BatteryProperties {
                is_present: Some(true),
                device_type: Some(2),
                state: Some(2),
                percentage: Some(80.0),
                energy_rate: Some(10.0),
                time_to_empty: Some(7200),
                time_to_full: Some(0),
            },
            Some(true),
        );
        assert!(changed);

        // Identical update reports no change.
        assert!(!reducer.update(
            &BatteryProperties {
                percentage: Some(80.0),
                ..Default::default()
            },
            None,
        ));

        // Partial update keeps state, rate, time_to, device_type, and on_battery.
        assert!(reducer.update(
            &BatteryProperties {
                percentage: Some(60.0),
                ..Default::default()
            },
            None,
        ));
        assert_eq!(
            reducer.snapshot(),
            PowerBattery {
                present: true,
                state: PowerBatteryState::Discharging,
                percent: Some(0.6),
                time_to: Some(7200),
                rate_w: Some(10.0),
                on_battery: true,
            }
        );

        // Non-finite percentage or rate yields None.
        assert!(reducer.update(
            &BatteryProperties {
                percentage: Some(f64::NAN),
                energy_rate: Some(f64::INFINITY),
                ..Default::default()
            },
            None,
        ));
        assert_eq!(reducer.snapshot().percent, None);
        assert_eq!(reducer.snapshot().rate_w, None);
    }

    #[test]
    fn profiles_present_partial_and_missing() {
        let mut reducer = ProfileReducer::new();
        assert_eq!(
            reducer.snapshot(),
            &PowerProfile {
                active: None,
                profiles: Vec::new(),
            }
        );
        assert!(!reducer.set_unavailable());

        assert!(reducer.update(ProfileProperties {
            active_profile: Some("balanced".to_owned()),
            profiles: Some(vec![
                ProfileEntry {
                    profile: Some("power-saver".to_owned()),
                    driver: Some("platform_profile".to_owned()),
                },
                ProfileEntry {
                    profile: Some("balanced".to_owned()),
                    driver: Some("platform_profile".to_owned()),
                },
                ProfileEntry {
                    profile: None,
                    driver: None,
                },
            ]),
        }));

        assert_eq!(
            reducer.snapshot(),
            &PowerProfile {
                active: Some("balanced".to_owned()),
                profiles: vec![
                    PowerProfileItem {
                        profile: "power-saver".to_owned(),
                        driver: "platform_profile".to_owned(),
                    },
                    PowerProfileItem {
                        profile: "balanced".to_owned(),
                        driver: "platform_profile".to_owned(),
                    },
                    PowerProfileItem {
                        profile: String::new(),
                        driver: String::new(),
                    },
                ],
            }
        );

        // Partial update keeps existing profiles list.
        assert!(reducer.update(ProfileProperties {
            active_profile: Some("power-saver".to_owned()),
            profiles: None,
        }));
        assert_eq!(reducer.snapshot().active.as_deref(), Some("power-saver"));
        assert_eq!(reducer.snapshot().profiles.len(), 3);

        // Daemon missing resets to unavailable.
        assert!(reducer.set_unavailable());
        assert_eq!(
            reducer.snapshot(),
            &PowerProfile {
                active: None,
                profiles: Vec::new(),
            }
        );
    }
}
