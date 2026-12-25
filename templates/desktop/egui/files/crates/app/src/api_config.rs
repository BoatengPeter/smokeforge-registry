//! Whether the app uses an API, and where it is. `build.rs` compiles this file too, so
//! it uses only the standard library.

const DEVELOPMENT_URL: &str = "http://localhost:8080";
const MISSING_URL: &str = "SMOKEFORGE_API_URL is not set. A release build with \
    SMOKEFORGE_API_MODE=api needs the address of your API, such as https://api.example.com";

/// Returns the address of the API, or `None` when the app works without one.
///
/// # Errors
///
/// Returns a message for the user when the API is on and its address is not usable. In
/// a release a missing address is an error; in development it means this computer.
pub fn resolve(
    mode: Option<&str>,
    url: Option<&str>,
    release: bool,
) -> Result<Option<String>, String> {
    if !matches!(mode, Some("api" | "1" | "true")) {
        return Ok(None);
    }

    let url = url.unwrap_or_default().trim();
    if url.is_empty() {
        return if release {
            Err(MISSING_URL.to_owned())
        } else {
            Ok(Some(DEVELOPMENT_URL.to_owned()))
        };
    }

    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    if host.is_none_or(str::is_empty) {
        return Err(format!(
            "SMOKEFORGE_API_URL is \"{url}\". It must start with https:// or http://"
        ));
    }

    Ok(Some(url.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://api.example.com";

    #[test]
    fn without_api_mode_there_is_no_address() {
        for mode in [None, Some(""), Some("local")] {
            assert_eq!(resolve(mode, Some(URL), true), Ok(None));
        }
    }

    #[test]
    fn only_development_falls_back_to_this_computer() {
        for url in [None, Some(""), Some("  ")] {
            let development = resolve(Some("api"), url, false);
            assert_eq!(development, Ok(Some(DEVELOPMENT_URL.to_owned())));

            let release = resolve(Some("api"), url, true).expect_err("must be refused");
            assert!(release.contains("SMOKEFORGE_API_URL"), "{release}");
        }
    }

    #[test]
    fn an_address_needs_a_scheme_and_a_host() {
        assert_eq!(
            resolve(Some("api"), Some(URL), true),
            Ok(Some(URL.to_owned()))
        );
        for url in ["api.example.com", "ftp://api.example.com", "https://"] {
            assert!(resolve(Some("api"), Some(url), true).is_err(), "{url}");
        }
    }
}
