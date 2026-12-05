//! Runtime configuration, read from the environment.
//!
//! * `FINITUM_URL` -- base URL of the API (default `https://finitum.app/api`).
//!   Must be HTTPS unless it points at the local machine.
//! * `FINITUM_API_KEY` or `FINITUM_API_KEY_FILE` -- the `fin_...` key. The file
//!   form keeps the secret out of agent config files.
//! * `FINITUM_READ_ONLY` -- `1`/`true` hides every write tool, whatever the
//!   key's scopes.

use anyhow::{Context, Result, bail};
use url::Url;

pub const DEFAULT_URL: &str = "https://finitum.app/api";

#[derive(Clone)]
pub struct Config {
    pub base_url: Url,
    pub api_key: String,
    pub read_only: bool,
}

impl std::fmt::Debug for Config {
    // Never print the key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("base_url", &self.base_url.as_str())
            .field("api_key", &"<redacted>")
            .field("read_only", &self.read_only)
            .finish()
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let get = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let key = match (get("FINITUM_API_KEY"), get("FINITUM_API_KEY_FILE")) {
            (Some(key), _) => key,
            (None, Some(path)) => std::fs::read_to_string(&path)
                .with_context(|| format!("reading FINITUM_API_KEY_FILE ({path})"))?,
            (None, None) => bail!("set FINITUM_API_KEY or FINITUM_API_KEY_FILE"),
        };
        let read_only = get("FINITUM_READ_ONLY")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        Self::new(
            &get("FINITUM_URL").unwrap_or_else(|| DEFAULT_URL.into()),
            &key,
            read_only,
        )
    }

    pub fn new(url: &str, api_key: &str, read_only: bool) -> Result<Self> {
        let api_key = api_key.trim().to_string();
        if !api_key.starts_with("fin_") || api_key.split('_').count() < 3 {
            bail!("the API key does not look like a Finitum key (fin_<prefix>_<secret>)");
        }
        let mut base_url = Url::parse(url.trim()).context("FINITUM_URL is not a valid URL")?;
        let local = matches!(
            base_url.host_str(),
            Some("localhost") | Some("127.0.0.1") | Some("[::1]") | Some("::1")
        );
        match base_url.scheme() {
            "https" => {}
            "http" if local => {}
            _ => bail!("FINITUM_URL must use https (plain http is only allowed for localhost)"),
        }
        // Make joins append to the path instead of replacing its last segment.
        if !base_url.path().ends_with('/') {
            let path = format!("{}/", base_url.path());
            base_url.set_path(&path);
        }
        Ok(Self {
            base_url,
            api_key,
            read_only,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "fin_abc123def456_secretsecret";

    #[test]
    fn accepts_https_and_normalizes_the_path() {
        let config = Config::new("https://finitum.app/api", KEY, false).unwrap();
        assert_eq!(config.base_url.as_str(), "https://finitum.app/api/");
        assert_eq!(
            config.base_url.join("expenses").unwrap().as_str(),
            "https://finitum.app/api/expenses"
        );
    }

    #[test]
    fn allows_plain_http_only_for_localhost() {
        assert!(Config::new("http://localhost:9090", KEY, false).is_ok());
        assert!(Config::new("http://127.0.0.1:9090", KEY, false).is_ok());
        assert!(Config::new("http://finitum.app/api", KEY, false).is_err());
        assert!(Config::new("ftp://finitum.app", KEY, false).is_err());
    }

    #[test]
    fn rejects_keys_that_are_not_finitum_keys() {
        assert!(Config::new(DEFAULT_URL, "sk-something", false).is_err());
        assert!(Config::new(DEFAULT_URL, "fin_only", false).is_err());
    }

    #[test]
    fn trims_the_key_read_from_a_file() {
        let config = Config::new(DEFAULT_URL, &format!("{KEY}\n"), false).unwrap();
        assert_eq!(config.api_key, KEY);
    }

    #[test]
    fn debug_output_never_contains_the_key() {
        let config = Config::new(DEFAULT_URL, KEY, false).unwrap();
        assert!(!format!("{config:?}").contains("secret"));
    }
}
