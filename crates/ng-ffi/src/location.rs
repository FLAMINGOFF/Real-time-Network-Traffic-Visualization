use super::runtime::Config;
use ng_engine::Engine;
use serde_json::Value;

#[derive(Default)]
pub(crate) struct Home {
    pub lat: f32,
    pub lon: f32,
    pub radius: f32,
    country: Option<String>,
}

impl Home {
    fn from_city(city: &Value, radius: f32) -> Option<Self> {
        let lat = city["lat"].as_f64()?;
        let lon = city["lon"].as_f64()?;
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        Some(Self {
            lat: lat as f32,
            lon: lon as f32,
            radius,
            country: city["country"].as_str().map(str::to_owned),
        })
    }

    pub fn resolve(config: &Config, choice: &Value) -> Self {
        let read = |name, _interval: ng_launch::Interval| {
            std::fs::read(config.resources.join(name))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        };
        if !choice.is_null()
            && let Some(cities) = read("cities.json", ng_launch::Interval::cities_json())
            && let Some(city) = cities.as_array().and_then(|items| {
                items.iter().find(|row| {
                    row["id"] == *choice
                        || choice
                            .as_u64()
                            .is_some_and(|n| row["id"].as_str() == Some(n.to_string().as_str()))
                })
            })
            && let Some(home) = Self::from_city(city, 50.0)
        {
            return home;
        }
        if config.kind == crate::NG_SOURCE_SYNTHETIC {
            return Self {
                lat: 37.7749,
                lon: -122.4194,
                radius: 50.0,
                country: Some("US".into()),
            };
        }
        read("timezones.json", ng_launch::Interval::timezones_json())
            .and_then(|map| Self::from_city(&map[&config.timezone], 1500.0))
            .unwrap_or_default()
    }

    pub fn apply(&self, engine: &mut Engine) {
        if self.radius > 0.0 {
            engine.set_home(
                self.lat.into(),
                self.lon.into(),
                self.radius.into(),
                self.country.as_deref(),
            );
        } else {
            engine.clear_home();
        }
    }
}
