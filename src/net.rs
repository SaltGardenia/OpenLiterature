//! Shared network configuration.

/// Respect the conventional proxy environment variables. Desktop apps launched
/// from a shell (or from a launcher that inherits them) otherwise ignore the
/// proxy and appear to hang on scholarly APIs.
pub fn proxy_from_env() -> Option<ureq::Proxy> {
    ureq::Proxy::try_from_env()
}
