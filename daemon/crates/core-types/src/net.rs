//! Wo eine Adresse liegt, für den Stand einer Sitzung (ADR-0026 Punkt 1,
//! GitHub #144).
//!
//! Der Modellserver einer Sitzung zeigt im Status, ob er auf diesem Rechner,
//! im eigenen Netz oder in der Cloud liegt. Die Einordnung rät nie in die
//! freundliche Richtung: Nur der Loopback ist „lokal", nur die privaten
//! Bereiche aus RFC 1918, Link-Local und Unique-Local sind „im eigenen Netz",
//! und jede andere Adresse ist „Cloud" — auch eine, die
//! [`crate::ip_is_private`] für den Schutz des Heimnetzes zu den privaten
//! zählt, etwa CGNAT (`100.64.0.0/10`): Dort sitzt der Anbieter, nicht der
//! Mensch. Ein Name, zu dem noch keine Verbindung bestand, ist „unbekannt"
//! und nie „lokal".

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Wo ein Endpunkt liegt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Auf diesem Rechner: der Loopback.
    Local,
    /// Im eigenen Netz: RFC 1918, Link-Local, Unique-Local.
    Lan,
    /// Jede andere Adresse.
    Cloud,
    /// Ein Name vor seiner ersten Verbindung; „not checked yet".
    Unknown,
}

/// Ordnet eine Adresse ein; siehe Modulbeschreibung.
///
/// IPv4 in IPv6 (`::ffff:a.b.c.d`) zählt wie die IPv4-Adresse darin.
#[must_use]
pub fn reach_of(ip: IpAddr) -> Reach {
    match ip {
        IpAddr::V4(v4) => reach_of_v4(v4),
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map_or_else(|| reach_of_v6(v6), reach_of_v4),
    }
}

/// Wo der Endpunkt `host` liegt: an der Adresse der letzten Verbindung, wenn
/// es eine gab, sonst an seinem Literal, wenn `host` eine Adresse ist; ein
/// Name ohne Verbindung ist [`Reach::Unknown`].
///
/// `host` darf eine IPv6-Adresse in eckigen Klammern sein, wie sie in einer
/// URL steht.
#[must_use]
pub fn reach_of_endpoint(host: &str, connected: Option<IpAddr>) -> Reach {
    if let Some(ip) = connected {
        return reach_of(ip);
    }
    let literal = host
        .strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host);
    literal.parse::<IpAddr>().map_or(Reach::Unknown, reach_of)
}

fn reach_of_v4(ip: Ipv4Addr) -> Reach {
    if ip.is_loopback() {
        Reach::Local
    } else if ip.is_private() || ip.is_link_local() {
        Reach::Lan
    } else {
        Reach::Cloud
    }
}

fn reach_of_v6(ip: Ipv6Addr) -> Reach {
    let first = ip.segments()[0];
    if ip.is_loopback() {
        Reach::Local
    } else if (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 {
        // Unique Local fc00::/7, Link-Local fe80::/10.
        Reach::Lan
    } else {
        Reach::Cloud
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::net::IpAddr;

    use super::{Reach, reach_of, reach_of_endpoint};

    fn of(text: &str) -> Reach {
        reach_of(text.parse::<IpAddr>().unwrap())
    }

    #[test]
    fn loopback_is_local() {
        assert_eq!(of("127.0.0.1"), Reach::Local);
        assert_eq!(of("127.8.9.10"), Reach::Local);
        assert_eq!(of("::1"), Reach::Local);
        assert_eq!(of("::ffff:127.0.0.1"), Reach::Local);
    }

    #[test]
    fn rfc_1918_is_lan() {
        assert_eq!(of("10.1.2.3"), Reach::Lan);
        assert_eq!(of("172.16.0.1"), Reach::Lan);
        assert_eq!(of("172.31.255.254"), Reach::Lan);
        assert_eq!(of("192.168.1.20"), Reach::Lan);
        assert_eq!(of("::ffff:192.168.1.20"), Reach::Lan);
    }

    #[test]
    fn link_local_is_lan() {
        assert_eq!(of("169.254.10.1"), Reach::Lan);
        assert_eq!(of("fe80::1"), Reach::Lan);
    }

    #[test]
    fn unique_local_is_lan() {
        assert_eq!(of("fd12:3456::1"), Reach::Lan);
        assert_eq!(of("fc00::1"), Reach::Lan);
    }

    /// Mutationsbeweis: CGNAT als LAN macht diesen Test rot. Das Netz eines
    /// Anbieters ist nicht das eigene.
    #[test]
    fn cgnat_and_every_other_address_is_cloud() {
        assert_eq!(of("100.64.0.1"), Reach::Cloud);
        assert_eq!(of("172.32.0.1"), Reach::Cloud);
        assert_eq!(of("8.8.8.8"), Reach::Cloud);
        assert_eq!(of("0.0.0.0"), Reach::Cloud);
        assert_eq!(of("2001:db8::1"), Reach::Cloud);
        assert_eq!(of("2606:4700::1111"), Reach::Cloud);
    }

    #[test]
    fn a_name_before_its_first_connection_is_unknown() {
        assert_eq!(reach_of_endpoint("llama.lan", None), Reach::Unknown);
        assert_eq!(reach_of_endpoint("localhost", None), Reach::Unknown);
        assert_eq!(
            reach_of_endpoint("llama.lan", Some("192.168.1.5".parse().unwrap())),
            Reach::Lan
        );
    }

    #[test]
    fn a_literal_is_classified_without_a_connection() {
        assert_eq!(reach_of_endpoint("127.0.0.1", None), Reach::Local);
        assert_eq!(reach_of_endpoint("[::1]", None), Reach::Local);
        assert_eq!(reach_of_endpoint("10.0.0.7", None), Reach::Lan);
        assert_eq!(reach_of_endpoint("100.64.0.1", None), Reach::Cloud);
    }
}
