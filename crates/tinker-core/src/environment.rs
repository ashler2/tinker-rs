//! Which kind of environment a connection points at.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Local,
    Staging,
    Production,
}

impl Environment {
    /// Infers the environment from an app's `APP_ENV` (`production`, `prod`, `staging`, `stage`;
    /// anything else is local).
    pub fn from_app_env(app_env: &str) -> Self {
        match app_env.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => Self::Production,
            "staging" | "stage" => Self::Staging,
            _ => Self::Local,
        }
    }

    /// An explicit setting wins; otherwise the reported `APP_ENV`; otherwise local.
    pub fn resolve(configured: Option<Self>, app_env: Option<&str>) -> Self {
        configured
            .or_else(|| app_env.map(Self::from_app_env))
            .unwrap_or(Self::Local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_snake_case() {
        assert_eq!(
            serde_json::to_string(&Environment::Production).unwrap(),
            "\"production\""
        );
        assert_eq!(
            serde_json::from_str::<Environment>("\"staging\"").unwrap(),
            Environment::Staging
        );
    }

    #[test]
    fn infers_from_app_env() {
        assert_eq!(
            Environment::from_app_env("production"),
            Environment::Production
        );
        assert_eq!(Environment::from_app_env(" Prod "), Environment::Production);
        assert_eq!(Environment::from_app_env("staging"), Environment::Staging);
        assert_eq!(Environment::from_app_env("local"), Environment::Local);
        assert_eq!(Environment::from_app_env("testing"), Environment::Local);
    }

    #[test]
    fn configured_beats_app_env() {
        use Environment::*;
        assert_eq!(
            Environment::resolve(Some(Staging), Some("production")),
            Staging
        );
        assert_eq!(Environment::resolve(None, Some("production")), Production);
        assert_eq!(Environment::resolve(None, None), Local);
    }
}
