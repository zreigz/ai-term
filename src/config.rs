use crate::protocol::{Backend, GenAi, ProviderProfile};
use anyhow::{Context, Result, ensure};
use directories::ProjectDirs;
use genai::resolver::AuthData;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub active: String,
    pub profiles: Vec<ProviderProfile>,
}

impl Default for Config {
    fn default() -> Self {
        let name = String::from("local-ollama");
        Self {
            active: name.clone(),
            profiles: vec![ProviderProfile {
                name,
                backend: Backend::GenAi(GenAi::default()),
            }],
        }
    }
}

// Backends resolve credentials at request time. Config only contains the reference.
pub trait SecretStore {
    fn auth(&self, name: &str) -> Result<AuthData>;
}

pub struct Environment;

impl SecretStore for Environment {
    fn auth(&self, name: &str) -> Result<AuthData> {
        Ok(AuthData::from_env(name))
    }
}

impl Config {
    fn path() -> Result<PathBuf> {
        let dirs = ProjectDirs::from("", "", "ai-term").context("Config directory unavailable")?;
        Ok(dirs.config_dir().join("config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        match fs::read_to_string(&path) {
            Ok(raw) => {
                let config: Self =
                    toml::from_str(&raw).with_context(|| format!("Read {}", path.display()))?;
                config.validate()?;
                Ok(config)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                let config = Self::default();
                config.save()?;
                Ok(config)
            }
            Err(e) => Err(e).with_context(|| format!("Read {}", path.display())),
        }
    }

    pub fn validate(&self) -> Result<()> {
        let mut names = HashSet::new();
        for p in &self.profiles {
            ensure!(
                !p.name.trim().is_empty() && names.insert(p.name.as_str()),
                "Give each profile a unique, nonempty name"
            );
            match &p.backend {
                Backend::GenAi(g) => {
                    ensure!(!g.model.trim().is_empty(), "Model is required");
                    if let Some(name) = &g.api_key_env {
                        ensure!(
                            !name.is_empty()
                                && !name.as_bytes()[0].is_ascii_digit()
                                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                            "Enter an environment variable name for authentication"
                        );
                    }
                    if let Some(url) = &g.base_url {
                        let address = url
                            .strip_prefix("http://")
                            .or_else(|| url.strip_prefix("https://"));
                        ensure!(
                            address.is_some_and(|s| !s.split('/').next().unwrap_or("").is_empty()
                                && !s.contains(['@', '?', '#'])
                                && !s.contains(char::is_whitespace)),
                            "Enter an HTTP(S) base URL without credentials or a query string"
                        );
                    }
                }
                Backend::Cli(cli) => {
                    ensure!(!cli.command.trim().is_empty(), "CLI command is required")
                }
            }
        }
        ensure!(
            names.contains(self.active.as_str()),
            "Select an active profile"
        );
        Ok(())
    }

    pub fn save(&self) -> Result<()> {
        self.validate()?;
        let path = Self::path()?;
        let dir = path.parent().context("Missing config directory")?;
        fs::create_dir_all(dir)?;
        let toml = toml::to_string_pretty(self)?;
        // A uniquely named, same-directory temporary file keeps interrupted/concurrent saves whole.
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let (tmp, mut file) = loop {
            let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".config-{}-{seq}.tmp", std::process::id()));
            match fs::File::create_new(&tmp) {
                Ok(file) => break (tmp, file),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        };
        let result = (|| {
            file.write_all(toml.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.with_context(|| format!("Save {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Cli, InputMode, Provider};

    #[test]
    fn default_profile_and_toml_roundtrip() {
        let mut config = Config::default();
        assert_eq!(config.active, "local-ollama");
        let Backend::GenAi(profile) = &config.profiles[0].backend else {
            panic!("expected GenAI")
        };
        assert_eq!(profile.provider, Provider::Ollama);
        assert_eq!(profile.model, "qwen2.5-coder:7b");
        assert_eq!(profile.base_url.as_deref(), Some("http://localhost:11434"));
        assert!(profile.api_key_env.is_none() && profile.is_local);
        config.profiles.push(ProviderProfile {
            name: "tool".into(),
            backend: Backend::Cli(Cli {
                command: "helper".into(),
                args: vec!["two words".into()],
                input_mode: InputMode::Arg,
                strip_ansi: true,
            }),
        });
        config.validate().unwrap();
        let raw = toml::to_string_pretty(&config).unwrap();
        assert_eq!(config, toml::from_str(&raw).unwrap());
    }
}
