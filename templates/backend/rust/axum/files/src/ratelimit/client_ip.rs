use std::{
    net::{IpAddr, SocketAddr},
    str::FromStr,
};

use axum::{
    extract::{ConnectInfo, Request},
    http::HeaderMap,
};

/// A trusted proxy address or CIDR range.
#[derive(Clone, Copy, Debug)]
pub struct Network {
    address: IpAddr,
    prefix: u32,
}

impl FromStr for Network {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || format!("invalid trusted proxy {value:?}");
        let (address, prefix) = match value.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (value, None),
        };
        let address: IpAddr = address.parse().map_err(|_| invalid())?;
        let bits = if address.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.map_or(Ok(bits), |prefix| prefix.parse().map_err(|_| invalid()))?;

        if prefix > bits {
            return Err(invalid());
        }

        Ok(Self { address, prefix })
    }
}

impl Network {
    fn contains(&self, address: IpAddr) -> bool {
        match (self.address, address) {
            (IpAddr::V4(network), IpAddr::V4(address)) => {
                let mask = u32::MAX.checked_shl(32 - self.prefix).unwrap_or(0);
                network.to_bits() & mask == address.to_bits() & mask
            }
            (IpAddr::V6(network), IpAddr::V6(address)) => {
                let mask = u128::MAX.checked_shl(128 - self.prefix).unwrap_or(0);
                network.to_bits() & mask == address.to_bits() & mask
            }
            _ => false,
        }
    }
}

/// Returns the client address. Forwarding headers count only when the peer is a
/// trusted proxy, and the nearest untrusted hop wins, so clients cannot spoof it.
#[must_use]
pub fn client_ip(request: &Request, trusted: &[Network]) -> Option<IpAddr> {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_canonical())?;
    let is_trusted = |address| trusted.iter().any(|network| network.contains(address));

    if !is_trusted(peer) {
        return Some(peer);
    }

    let forwarded = header(request.headers(), "x-forwarded-for").and_then(|value| {
        let mut client = None;

        for hop in value.rsplit(',') {
            let address = hop.trim().parse::<IpAddr>().ok()?.to_canonical();
            client = Some(address);

            if !is_trusted(address) {
                break;
            }
        }

        client
    });

    forwarded
        .or_else(|| header(request.headers(), "x-real-ip")?.trim().parse().ok())
        .or(Some(peer))
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    let values: Vec<_> = headers
        .get_all(name)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect();

    (!values.is_empty()).then(|| values.join(","))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;

    use super::*;

    fn resolve(peer: &str, forwarded: &str, trusted: &[&str]) -> String {
        let mut request = Request::builder()
            .header("x-forwarded-for", forwarded)
            .body(Body::empty())
            .unwrap();
        let peer: IpAddr = peer.parse().unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(peer, 1)));
        let trusted: Vec<Network> = trusted.iter().map(|n| n.parse().unwrap()).collect();

        client_ip(&request, &trusted).unwrap().to_string()
    }

    #[test]
    fn forwarded_addresses_need_a_trusted_peer() {
        assert_eq!(resolve("203.0.113.1", "198.51.100.7", &[]), "203.0.113.1");
        assert_eq!(
            resolve(
                "10.0.0.2",
                "1.1.1.1, 198.51.100.7, 10.0.0.9",
                &["10.0.0.0/8"]
            ),
            "198.51.100.7"
        );
        assert_eq!(resolve("10.0.0.2", "nonsense", &["10.0.0.0/8"]), "10.0.0.2");
        assert!("10.0.0.0/40".parse::<Network>().is_err());
    }
}
