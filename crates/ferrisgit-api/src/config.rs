use std::env::VarError;
use std::time::Duration;

use ferrisgit_infrastructure::aes_gcm_encryptor::AesGcmSecretEncryptor;
use ferrisgit_infrastructure::kubernetes::pod_spec::JobPodLimits;

use crate::client_ip::{Cidr, parse_cidr_list};

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub jwt_secret: String,
    pub storage_root: String,
    pub bind_addr: String,
    pub static_dir: String,
    pub bootstrap_admin_username: Option<String>,
    pub bootstrap_admin_password: Option<String>,
    pub settings_encryption_key: [u8; 32],
    /// Bare origin, no path or trailing slash. Mail links are built from it.
    pub public_url: String,
    /// The server as Kubernetes job Pods reach it, to clone their repository: `JOB_SERVER_URL`, else `public_url`. An
    /// in-cluster address (`http://ferrisgit.ferrisgit.svc:8080`) spares the Pods a trip through the ingress.
    pub job_server_url: String,
    /// From `TRUSTED_PROXY_CIDRS`. Empty means `X-Forwarded-For` is never trusted (see `client_ip`).
    pub trusted_proxy_cidrs: Vec<Cidr>,
    /// The key `settings_encryption_key` replaces, for as long as something is still encrypted with it.
    pub previous_settings_encryption_key: Option<[u8; 32]>,
    /// What one job may take on Kubernetes.
    pub job_pod_limits: JobPodLimits,
}

fn encryption_key(name: &str, raw: &str) -> [u8; 32] {
    raw.as_bytes()
        .try_into()
        .unwrap_or_else(|_| panic!("{name} must be exactly 32 bytes long, got {}", raw.len()))
}

/// A quantity as Kubernetes writes them: a positive number, then maybe a unit.
fn is_quantity(raw: &str) -> bool {
    let unit = raw.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    raw[..raw.len() - unit.len()]
        .parse::<f64>()
        .is_ok_and(|number| number > 0.0)
        && ["", "m", "k", "M", "G", "T", "Ki", "Mi", "Gi", "Ti"].contains(&unit)
}

fn job_pod_limits(var: impl Fn(&str) -> Option<String>) -> JobPodLimits {
    let quantity = |name: &str| {
        let raw = var(name)?;
        assert!(
            is_quantity(&raw),
            "{name} must be a quantity such as 2, 500m or 4Gi, got {raw:?}"
        );
        Some(raw)
    };
    let default = JobPodLimits::default();
    JobPodLimits {
        time: var("JOB_TIMEOUT_MINUTES").map_or(default.time, |raw| {
            let minutes = raw
                .parse::<u64>()
                .ok()
                .filter(|minutes| (1..=7 * 24 * 60).contains(minutes));
            Duration::from_secs(
                60 * minutes
                    .expect("JOB_TIMEOUT_MINUTES must be a number of minutes, a week at most"),
            )
        }),
        cpu: quantity("JOB_CPU_LIMIT"),
        memory: quantity("JOB_MEMORY_LIMIT"),
        disk: quantity("JOB_DISK_LIMIT").unwrap_or(default.disk),
    }
}

/// How every secret of `.env.example` and of the chart's example values begins. They are long enough to pass the other
/// checks and anyone can read them: with that `JWT_SECRET`, anyone can sign a session for any account.
const EXAMPLE_SECRET_PREFIX: &str = "change-me";

fn is_example_secret(value: &str) -> bool {
    value.starts_with(EXAMPLE_SECRET_PREFIX)
}

/// Returns the normalised origin, or the message the server panics with.
fn parse_public_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    // The WHATWG parser silently drops tabs and newlines and turns `\` into `/`, so refuse them up front.
    if trimmed
        .chars()
        .any(|c| c == '\\' || c.is_control() || c.is_whitespace())
    {
        return Err(
            "PUBLIC_URL must not contain whitespace, control characters or backslashes".to_string(),
        );
    }
    // The parser would also take `https:example.com`, so insist on a literal `://`.
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return Err("PUBLIC_URL must start with http:// or https://".to_string());
    }
    let url = url::Url::parse(trimmed)
        .map_err(|error| format!("PUBLIC_URL is not a valid origin ({error})"))?;
    if url.host().is_none() {
        return Err("PUBLIC_URL must contain a host".to_string());
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("PUBLIC_URL must be a bare origin (scheme, host and optional port; no path, query, fragment or credentials)".to_string());
    }
    Ok(url.origin().ascii_serialization())
}

impl Config {
    /// Reads what the replaced key encrypted too.
    pub fn secret_encryptor(&self) -> AesGcmSecretEncryptor {
        let encryptor = AesGcmSecretEncryptor::new(&self.settings_encryption_key);
        match &self.previous_settings_encryption_key {
            Some(previous) => encryptor.with_previous_key(previous),
            None => encryptor,
        }
    }

    pub fn from_env() -> Self {
        Self::read(|name| std::env::var(name))
    }

    /// `var` stands for the environment, so that the tests don't change the one all of them share.
    fn read(var: impl Fn(&str) -> Result<String, VarError>) -> Self {
        let jwt_secret = var("JWT_SECRET").expect("JWT_SECRET must be set");
        assert!(
            jwt_secret.len() >= 32,
            "JWT_SECRET must be at least 32 characters long, got {}",
            jwt_secret.len()
        );
        assert!(
            !is_example_secret(&jwt_secret),
            "JWT_SECRET is the example value, which anyone can read: generate one, with `openssl rand -base64 48` for example"
        );

        let settings_encryption_key_raw =
            var("SETTINGS_ENCRYPTION_KEY").expect("SETTINGS_ENCRYPTION_KEY must be set");
        // Not refused, or an instance that runs with it couldn't start again: replacing it takes the former one too.
        if is_example_secret(&settings_encryption_key_raw) {
            tracing::error!(
                "SETTINGS_ENCRYPTION_KEY is the example value, which anyone can read: the secrets in the database are not protected. Set a new one, and this one as SETTINGS_ENCRYPTION_KEY_PREVIOUS"
            );
        }
        let settings_encryption_key =
            encryption_key("SETTINGS_ENCRYPTION_KEY", &settings_encryption_key_raw);
        let given = |name: &str| {
            let value = var(name).ok()?.trim().to_string();
            (!value.is_empty()).then_some(value)
        };
        let previous_settings_encryption_key = given("SETTINGS_ENCRYPTION_KEY_PREVIOUS")
            .map(|raw| encryption_key("SETTINGS_ENCRYPTION_KEY_PREVIOUS", &raw));

        let public_url_raw = var("PUBLIC_URL").expect("PUBLIC_URL must be set");
        let public_url = parse_public_url(&public_url_raw)
            .unwrap_or_else(|reason| panic!("{reason}, got {public_url_raw:?}"));

        let job_server_url = match var("JOB_SERVER_URL")
            .ok()
            .filter(|raw| !raw.trim().is_empty())
        {
            Some(raw) => parse_public_url(&raw)
                .map_err(|reason| reason.replace("PUBLIC_URL", "JOB_SERVER_URL"))
                .unwrap_or_else(|reason| panic!("{reason}, got {raw:?}")),
            None => public_url.clone(),
        };

        let trusted_proxy_cidrs = parse_cidr_list(&var("TRUSTED_PROXY_CIDRS").unwrap_or_default())
            .unwrap_or_else(|reason| panic!("TRUSTED_PROXY_CIDRS: {reason}"));

        Self {
            database_url: var("DATABASE_URL").expect("DATABASE_URL must be set"),
            jwt_secret,
            storage_root: var("STORAGE_ROOT").unwrap_or_else(|_| "./data".to_string()),
            bind_addr: var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".to_string()),
            static_dir: var("STATIC_DIR").unwrap_or_else(|_| "./static".to_string()),
            bootstrap_admin_username: var("FERRISGIT_BOOTSTRAP_ADMIN_USERNAME")
                .ok()
                .filter(|s| !s.is_empty()),
            bootstrap_admin_password: var("FERRISGIT_BOOTSTRAP_ADMIN_PASSWORD")
                .ok()
                .filter(|s| !s.is_empty()),
            settings_encryption_key,
            public_url,
            job_server_url,
            trusted_proxy_cidrs,
            previous_settings_encryption_key,
            job_pod_limits: job_pod_limits(given),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: [(&str, &str); 4] = [
        ("DATABASE_URL", "postgres://x"),
        ("JWT_SECRET", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        (
            "SETTINGS_ENCRYPTION_KEY",
            "kkkkkkkkkkkkkkkkkkkkkkkkkkkkkkkk",
        ),
        ("PUBLIC_URL", "https://app.example.com"),
    ];

    /// The configuration read from a valid environment where `changes` replace or add variables.
    fn read_with(changes: &[(&str, &str)]) -> Config {
        Config::read(|name| {
            changes
                .iter()
                .chain(&VALID)
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
                .ok_or(VarError::NotPresent)
        })
    }

    #[test]
    #[should_panic(expected = "JWT_SECRET must be at least")]
    fn a_too_short_jwt_secret_is_refused() {
        read_with(&[("JWT_SECRET", "short")]);
    }

    #[test]
    fn the_secrets_of_the_example_files_are_recognised() {
        let env = include_str!("../../../.env.example");
        let values = include_str!("../../../helm/ferrisgit/values-secrets.example.yaml");
        for (file, key, separator) in [
            (env, "JWT_SECRET", "="),
            (env, "SETTINGS_ENCRYPTION_KEY", "="),
            (env, "FERRISGIT_BOOTSTRAP_ADMIN_PASSWORD", "="),
            (values, "jwtSecret", ": "),
            (values, "settingsEncryptionKey", ": "),
        ] {
            let value = file
                .lines()
                .find_map(|line| line.trim().strip_prefix(&format!("{key}{separator}")))
                .unwrap_or_else(|| panic!("no {key}"))
                .trim_matches('"');
            assert!(is_example_secret(value), "{key}: {value}");
        }
    }

    #[test]
    #[should_panic(expected = "JWT_SECRET is the example value")]
    fn the_example_jwt_secret_is_refused() {
        read_with(&[("JWT_SECRET", "change-me-to-a-long-random-string")]);
    }

    #[test]
    #[should_panic(expected = "SETTINGS_ENCRYPTION_KEY must be exactly 32 bytes")]
    fn a_settings_encryption_key_of_the_wrong_length_is_refused() {
        read_with(&[("SETTINGS_ENCRYPTION_KEY", "too-short")]);
    }

    #[test]
    #[should_panic(expected = "PUBLIC_URL must be set")]
    fn a_missing_public_url_is_refused() {
        Config::read(|name| match name {
            "PUBLIC_URL" => Err(VarError::NotPresent),
            _ => VALID
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
                .ok_or(VarError::NotPresent),
        });
    }

    #[test]
    #[should_panic(expected = "PUBLIC_URL must start with http:// or https://")]
    fn a_public_url_with_another_scheme_is_refused() {
        read_with(&[("PUBLIC_URL", "ftp://x")]);
    }

    #[test]
    #[should_panic(expected = "PUBLIC_URL must be a bare origin")]
    fn a_public_url_with_a_path_is_refused() {
        read_with(&[("PUBLIC_URL", "https://app.example.com/ferrisgit")]);
    }

    #[test]
    fn a_valid_public_url_loses_its_trailing_slash() {
        let config = read_with(&[("PUBLIC_URL", "https://app.example.com/")]);
        assert_eq!(config.public_url, "https://app.example.com");
    }

    #[test]
    fn parse_public_url_accepts_bare_origins() {
        assert_eq!(
            parse_public_url("http://localhost:4200"),
            Ok("http://localhost:4200".to_string())
        );
        assert_eq!(
            parse_public_url("https://ferrisgit.example.com"),
            Ok("https://ferrisgit.example.com".to_string())
        );
        assert_eq!(
            parse_public_url("https://ferrisgit.example.com/"),
            Ok("https://ferrisgit.example.com".to_string())
        );
        assert_eq!(
            parse_public_url("  http://127.0.0.1:8080/ \n"),
            Ok("http://127.0.0.1:8080".to_string())
        );
        // Host and scheme lower-cased, default port dropped, IPv6 keeps its brackets.
        assert_eq!(
            parse_public_url("HTTPS://Example.COM"),
            Ok("https://example.com".to_string())
        );
        assert_eq!(
            parse_public_url("https://app.example.com:443"),
            Ok("https://app.example.com".to_string())
        );
        assert_eq!(
            parse_public_url("http://app.example.com:80/"),
            Ok("http://app.example.com".to_string())
        );
        assert_eq!(
            parse_public_url("http://[::1]:8080"),
            Ok("http://[::1]:8080".to_string())
        );
    }

    #[test]
    fn parse_public_url_rejects_everything_else() {
        for bad in [
            "",
            "localhost:4200",
            "ftp://x",
            "//example.com",
            "http://",
            "https:///",
            "https://example.com/app",
            "https://example.com//",
            "https://example.com?x=1",
            "https://example.com/?x=1",
            "https://example.com#frag",
            "https://user:pw@example.com",
            "https://exa mple.com",
            "https://:8080",
            "https://host:abc",
            "https://host:99999",
            "https://exa\tmple.com",
            "https://exa\u{0}mple.com",
            "https://exa\u{a0}mple.com",
            "https://host\\evil",
            "https://host\\",
            "https://user@example.com",
            "https://example.com/path/",
            "https://example.com?",
            "https://example.com#",
            "https:example.com",
        ] {
            assert!(parse_public_url(bad).is_err(), "{bad:?} must be refused");
        }
    }

    #[test]
    fn trusted_proxy_cidrs_default_to_none() {
        assert!(
            read_with(&[]).trusted_proxy_cidrs.is_empty(),
            "X-Forwarded-For is never trusted unless configured"
        );
        assert!(
            read_with(&[("TRUSTED_PROXY_CIDRS", "  ")])
                .trusted_proxy_cidrs
                .is_empty()
        );
    }

    #[test]
    fn trusted_proxy_cidrs_are_parsed() {
        let config = read_with(&[("TRUSTED_PROXY_CIDRS", "10.2.0.0/16, fd00::/8")]);
        assert_eq!(config.trusted_proxy_cidrs.len(), 2);
        assert!(config.trusted_proxy_cidrs[0].contains("10.2.0.9".parse().unwrap()));
        assert!(config.trusted_proxy_cidrs[1].contains("fd00::1".parse().unwrap()));
    }

    #[test]
    #[should_panic(expected = "TRUSTED_PROXY_CIDRS: invalid entry \"10.2.0.0/40\"")]
    fn an_invalid_trusted_proxy_cidr_is_named() {
        read_with(&[("TRUSTED_PROXY_CIDRS", "10.2.0.0/16,10.2.0.0/40")]);
    }

    #[test]
    fn jobs_have_limits_and_a_typo_in_one_stops_the_startup() {
        assert_eq!(read_with(&[]).job_pod_limits, JobPodLimits::default());
        let limits = read_with(&[
            ("JOB_TIMEOUT_MINUTES", "30"),
            ("JOB_MEMORY_LIMIT", "4Gi"),
            ("JOB_CPU_LIMIT", ""),
        ])
        .job_pod_limits;
        assert_eq!(limits.time, Duration::from_secs(30 * 60));
        assert_eq!(limits.memory.as_deref(), Some("4Gi"));
        assert_eq!(limits.cpu, None);
        for raw in ["2", "500m", "1.5", "4Gi"] {
            assert!(is_quantity(raw), "{raw}");
        }
        for raw in ["", "Gi", "0", "4 Gi", "lots", "-1"] {
            assert!(!is_quantity(raw), "{raw}");
        }
    }

    #[test]
    fn the_replaced_encryption_key_is_optional() {
        assert!(read_with(&[]).previous_settings_encryption_key.is_none());
        let former = "p".repeat(32);
        let config = read_with(&[("SETTINGS_ENCRYPTION_KEY_PREVIOUS", former.as_str())]);
        assert_eq!(config.previous_settings_encryption_key, Some([b'p'; 32]));
    }
}
