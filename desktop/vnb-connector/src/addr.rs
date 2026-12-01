//! Address rules: the same as the Crew hub (src/vnb/policy.ts) and the Node connector (web/static/vnb/valnivo-vnb-connector.mjs).
//! Every address is checked after this computer resolved the name, and the connector connects to that exact address.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// public | private | cgnat | loopback | link_local | metadata | multicast | unspecified | reserved
pub fn classify(ip: IpAddr) -> &'static str {
    match ip {
        IpAddr::V4(v) => classify4(v),
        IpAddr::V6(v) => {
            if let Some(inner) = embedded_v4(&v) {
                return classify4(inner);
            }
            let w = v.segments();
            if v.is_unspecified() {
                "unspecified"
            } else if v.is_loopback() {
                "loopback"
            } else if w[0] & 0xffc0 == 0xfe80 {
                "link_local"
            } else if w[0] & 0xfe00 == 0xfc00 {
                if w[0] == 0xfd00 && w[1] == 0x0ec2 { "metadata" } else { "private" }
            } else if w[0] & 0xff00 == 0xff00 {
                "multicast"
            } else if (w[0] == 0x2001 && w[1] == 0x0db8) || (w[0] == 0x0100 && w[1] == 0 && w[2] == 0 && w[3] == 0) {
                "reserved"                                    // documentation, and 100::/64 (discard-only), as in src/vnb/policy.ts
            } else {
                "public"
            }
        }
    }
}

fn classify4(v: Ipv4Addr) -> &'static str {
    let [a, b, c, _] = v.octets();
    if a == 0 {
        return "unspecified";
    }
    if a == 127 {
        return "loopback";
    }
    if a == 169 && b == 254 {
        return if c == 169 { "metadata" } else { "link_local" };
    }
    if a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) {
        return "private";
    }
    if a == 100 && (64..=127).contains(&b) {
        return "cgnat";
    }
    if (224..=239).contains(&a) {
        return "multicast";
    }
    if a >= 240
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || (a == 192 && b == 88 && c == 99)
    {
        return "reserved";
    }
    "public"
}

/// IPv4-mapped / IPv4-compatible, NAT64 (64:ff9b::/96) and 6to4 (2002::/16) addresses carry an IPv4 address: it is judged as IPv4
pub fn embedded_v4(v: &Ipv6Addr) -> Option<Ipv4Addr> {
    let w = v.segments();
    let q = |a: u16, b: u16| Ipv4Addr::new((a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8);
    if w[..5].iter().all(|x| *x == 0) && (w[5] == 0xffff || w[5] == 0) {
        if w[5] == 0 && w[6] == 0 {
            return None;
        }
        return Some(q(w[6], w[7]));
    }
    if w[0] == 0x64 && w[1] == 0xff9b {
        return Some(q(w[6], w[7]));
    }
    if w[0] == 0x2002 {
        return Some(q(w[1], w[2]));
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cidr {
    base: IpAddr,
    bits: u8,
}

impl Cidr {
    pub fn parse(s: &str) -> Option<Cidr> {
        let (ip, bits) = s.split_once('/')?;
        let base: IpAddr = ip.parse().ok()?;
        if bits.is_empty() || bits.len() > 3 || !bits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let bits: u8 = bits.parse().ok()?;
        let max = if base.is_ipv4() { 32 } else { 128 };
        (bits <= max).then_some(Cidr { base, bits })
    }
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v) => embedded_v4(&v).map(IpAddr::V4).unwrap_or(ip),
            v4 => v4,
        };
        match (ip, self.base) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let m = if self.bits == 0 { 0 } else { u32::MAX << (32 - self.bits) };
                (u32::from(a) & m) == (u32::from(b) & m)
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let m = if self.bits == 0 { 0 } else { u128::MAX << (128 - self.bits) };
                (u128::from(a) & m) == (u128::from(b) & m)
            }
            _ => false,
        }
    }
}

/// may this computer connect to a resolved address? A private range needs BOTH the organization's list (sent by the hub with each
/// open) and this computer's own consent (`lan`: the person allowed their local networks in the app). Never loopback, link-local or metadata.
pub fn allowed(ip: IpAddr, hub_priv: &[Cidr], lan: bool) -> Result<(), &'static str> {
    match classify(ip) {
        "public" => Ok(()),
        "private" | "cgnat" => {
            if lan && hub_priv.iter().any(|c| c.contains(ip)) {
                Ok(())
            } else {
                Err("lan_not_allowed")
            }
        }
        _ => Err("address_denied"),
    }
}

/// a localhost port this computer may open (the hub's own blocklist: never SSH, mail, DNS, file sharing, remote desktop or databases)
pub fn ok_local_port(p: u16) -> bool {
    p > 0 && ![22, 23, 25, 53, 135, 139, 445, 3389, 5432, 6379].contains(&p)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }
    #[test]
    fn classes_match_the_hub() {
        for (a, want) in [
            ("8.8.8.8", "public"),
            ("10.35.200.24", "private"),
            ("172.16.0.1", "private"),
            ("172.32.0.1", "public"),
            ("192.168.1.1", "private"),
            ("100.64.1.1", "cgnat"),
            ("127.0.0.1", "loopback"),
            ("169.254.169.254", "metadata"),
            ("169.254.1.1", "link_local"),
            ("0.0.0.0", "unspecified"),
            ("224.0.0.1", "multicast"),
            ("192.0.2.1", "reserved"),
            ("::1", "loopback"),
            ("::", "unspecified"),
            ("::ffff:127.0.0.1", "loopback"),
            ("::ffff:10.1.2.3", "private"),
            ("64:ff9b::a9fe:a9fe", "metadata"),
            ("2002:7f00:1::", "loopback"),
            ("fe80::1", "link_local"),
            ("fd00:ec2::254", "metadata"),
            ("fd12::1", "private"),
            ("ff02::1", "multicast"),
            ("2001:db8::1", "reserved"),
            ("100::1", "reserved"),
            ("2a00:1450::1", "public"),
        ] {
            assert_eq!(classify(ip(a)), want, "{a}");
        }
    }
    #[test]
    fn private_needs_the_org_list_and_the_persons_consent() {
        let org = vec![Cidr::parse("10.0.0.0/8").unwrap()];
        assert_eq!(allowed(ip("10.35.200.24"), &org, true), Ok(()));
        assert_eq!(allowed(ip("10.35.200.24"), &org, false), Err("lan_not_allowed"));
        assert_eq!(allowed(ip("10.35.200.24"), &[], true), Err("lan_not_allowed"));
        assert_eq!(allowed(ip("192.168.1.1"), &org, true), Err("lan_not_allowed"));
        assert_eq!(allowed(ip("::ffff:10.1.2.3"), &org, true), Ok(()), "a mapped address is judged as IPv4");
        assert_eq!(allowed(ip("127.0.0.1"), &org, true), Err("address_denied"));
        assert_eq!(allowed(ip("169.254.169.254"), &org, true), Err("address_denied"));
        assert_eq!(allowed(ip("1.1.1.1"), &[], false), Ok(()));
    }
    #[test]
    fn cidrs() {
        assert!(Cidr::parse("10.0.0.0/8").is_some());
        assert!(Cidr::parse("10.0.0.0/33").is_none());
        assert!(Cidr::parse("10.0.0.0").is_none());
        assert!(Cidr::parse("10.0.0.0/+8").is_none());
        assert!(Cidr::parse("fd00::/8").unwrap().contains(ip("fd12::1")));
        assert!(!Cidr::parse("10.35.0.0/16").unwrap().contains(ip("10.36.0.1")));
    }
    #[test]
    fn local_ports() {
        assert!(ok_local_port(3000));
        assert!(!ok_local_port(22) && !ok_local_port(5432) && !ok_local_port(0));
    }
}
