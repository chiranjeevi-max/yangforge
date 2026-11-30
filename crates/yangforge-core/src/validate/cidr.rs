//! Exact IPv4 and IPv6 address and prefix parsing.

/// A parsed address or prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    /// 4 or 6.
    pub family: u8,
    /// Prefix length in bits.
    pub prefix: u8,
    /// Whether bits below the prefix are set.
    pub host_bits_set: bool,
}

/// Why an address or prefix did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CidrError {
    /// 4 or 6, when the family was recognised.
    pub family: Option<u8>,
    /// Failing octet, group, or prefix digit.
    pub at: usize,
    /// Human-readable reason.
    pub message: String,
}

/// Parses an address or prefix, optionally requiring one family.
pub fn parse_cidr(text: &str, family: Option<u8>) -> Result<Cidr, CidrError> {
    let (address, prefix) = match text.split_once('/') {
        Some((address, prefix)) => (address, Some(prefix)),
        None => (text, None),
    };
    if address.contains(':') {
        if family.is_some_and(|family| family != 6) {
            return Err(CidrError {
                family: Some(6),
                at: 0,
                message: "expected an IPv4 address".to_string(),
            });
        }
        parse_ipv6(address, prefix)
    } else {
        if family.is_some_and(|family| family != 4) {
            return Err(CidrError {
                family: Some(4),
                at: 0,
                message: "expected an IPv6 address".to_string(),
            });
        }
        parse_ipv4(address, prefix)
    }
}

fn parse_ipv4(address: &str, prefix: Option<&str>) -> Result<Cidr, CidrError> {
    let mut octets = [0u8; 4];
    let parts: Vec<&str> = address.split('.').collect();
    if parts.len() != 4 {
        return Err(CidrError {
            family: Some(4),
            at: 0,
            message: "an IPv4 address has four octets".to_string(),
        });
    }
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(CidrError {
                family: Some(4),
                at: index,
                message: "an octet is one to three decimal digits".to_string(),
            });
        }
        if part.len() > 1 && part.starts_with('0') {
            return Err(CidrError {
                family: Some(4),
                at: index,
                message: "an octet must not have a leading zero".to_string(),
            });
        }
        let value = part.parse::<u16>().map_err(|_| CidrError {
            family: Some(4),
            at: index,
            message: "octet is not a number".to_string(),
        })?;
        if value > 255 {
            return Err(CidrError {
                family: Some(4),
                at: index,
                message: "octet is greater than 255".to_string(),
            });
        }
        octets[index] = u8::try_from(value).unwrap_or(0);
    }
    let prefix = match prefix {
        Some(prefix) => parse_prefix(prefix, 32, 4)?,
        None => 32,
    };
    let mut host_bits_set = false;
    let full = u32::from_be_bytes(octets);
    if prefix < 32 {
        let mask = u32::MAX << (32 - prefix);
        host_bits_set = full & !mask != 0;
    }
    Ok(Cidr {
        family: 4,
        prefix,
        host_bits_set,
    })
}

fn parse_ipv6(address: &str, prefix: Option<&str>) -> Result<Cidr, CidrError> {
    let (head, tail) = match address.split_once("::") {
        Some((head, tail)) => (head, Some(tail)),
        None => (address, None),
    };
    if tail.is_some_and(|tail| tail.contains("::")) {
        return Err(CidrError {
            family: Some(6),
            at: 0,
            message: "an IPv6 address has at most one `::`".to_string(),
        });
    }
    let mut groups: Vec<u16> = Vec::new();
    for part in head.split(':').filter(|part| !part.is_empty()) {
        groups.push(parse_group(part)?);
    }
    let mut tail_groups: Vec<u16> = Vec::new();
    if let Some(tail) = tail {
        for part in tail.split(':').filter(|part| !part.is_empty()) {
            if part.contains('.') {
                let embedded = parse_embedded_ipv4(part)?;
                tail_groups.push((embedded >> 16) as u16);
                tail_groups.push((embedded & 0xffff) as u16);
            } else {
                tail_groups.push(parse_group(part)?);
            }
        }
    }
    let total = groups.len().saturating_add(tail_groups.len());
    if tail.is_some() {
        if total > 7 {
            return Err(CidrError {
                family: Some(6),
                at: 0,
                message: "`::` must stand for at least one group".to_string(),
            });
        }
    } else if total != 8 {
        return Err(CidrError {
            family: Some(6),
            at: 0,
            message: "an IPv6 address has eight groups".to_string(),
        });
    }
    let missing = 8usize.saturating_sub(total);
    let mut all = groups;
    all.extend(std::iter::repeat_n(0u16, missing));
    all.extend(tail_groups);
    let prefix = match prefix {
        Some(prefix) => parse_prefix(prefix, 128, 6)?,
        None => 128,
    };
    let mut host_bits_set = false;
    if prefix < 128 {
        let mut remaining = u32::from(prefix);
        for group in &all {
            if remaining >= 16 {
                remaining -= 16;
            } else if remaining > 0 {
                let mask = 0xffffu16 << (16 - remaining);
                if group & !mask != 0 {
                    host_bits_set = true;
                }
                remaining = 0;
            } else if *group != 0 {
                host_bits_set = true;
            }
        }
    }
    Ok(Cidr {
        family: 6,
        prefix,
        host_bits_set,
    })
}

fn parse_group(part: &str) -> Result<u16, CidrError> {
    if part.is_empty() || part.len() > 4 || !part.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(CidrError {
            family: Some(6),
            at: 0,
            message: "a group is one to four hexadecimal digits".to_string(),
        });
    }
    u16::from_str_radix(part, 16).map_err(|_| CidrError {
        family: Some(6),
        at: 0,
        message: "group is not a hexadecimal number".to_string(),
    })
}

fn parse_embedded_ipv4(part: &str) -> Result<u32, CidrError> {
    let parsed = parse_ipv4(part, None)?;
    let mut octets = [0u8; 4];
    let parts: Vec<&str> = part.split('.').collect();
    for (index, value) in parts.iter().enumerate() {
        octets[index] = value.parse::<u8>().unwrap_or(0);
    }
    let _ = parsed;
    Ok(u32::from_be_bytes(octets))
}

fn parse_prefix(prefix: &str, max: u8, family: u8) -> Result<u8, CidrError> {
    if prefix.is_empty() || !prefix.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(CidrError {
            family: Some(family),
            at: 0,
            message: "a prefix length is decimal digits".to_string(),
        });
    }
    if prefix.len() > 1 && prefix.starts_with('0') {
        return Err(CidrError {
            family: Some(family),
            at: 0,
            message: "a prefix length must not have a leading zero".to_string(),
        });
    }
    let value = prefix.parse::<u16>().map_err(|_| CidrError {
        family: Some(family),
        at: 0,
        message: "prefix length is not a number".to_string(),
    })?;
    if value > u16::from(max) {
        return Err(CidrError {
            family: Some(family),
            at: 0,
            message: format!("prefix length must be 0..{max}"),
        });
    }
    u8::try_from(value).map_err(|_| CidrError {
        family: Some(family),
        at: 0,
        message: "prefix length is too large".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::parse_cidr;

    #[test]
    fn ipv4_prefixes_are_exact() {
        let result = parse_cidr("192.0.2.1/24", Some(4));
        assert!(result.is_ok());
        let Ok(cidr) = result else { return };
        assert_eq!(cidr.family, 4);
        assert_eq!(cidr.prefix, 24);
        assert!(cidr.host_bits_set);
        let host = parse_cidr("192.0.2.0/24", Some(4));
        assert!(host.is_ok());
        let Ok(host) = host else { return };
        assert!(!host.host_bits_set);
        assert!(parse_cidr("192.0.02.1", Some(4)).is_err());
        assert!(parse_cidr("256.0.0.1", Some(4)).is_err());
        assert!(parse_cidr("1.2.3", Some(4)).is_err());
        assert!(parse_cidr("1.2.3.4/33", Some(4)).is_err());
    }

    #[test]
    fn ipv6_prefixes_are_exact() {
        let result = parse_cidr("2001:db8::1/64", Some(6));
        assert!(result.is_ok());
        let Ok(cidr) = result else { return };
        assert_eq!(cidr.family, 6);
        assert_eq!(cidr.prefix, 64);
        assert!(cidr.host_bits_set);
        let host = parse_cidr("2001:db8::/64", Some(6));
        assert!(host.is_ok());
        let Ok(host) = host else { return };
        assert!(!host.host_bits_set);
        assert!(parse_cidr("2001::db8::1", Some(6)).is_err());
        assert!(parse_cidr("2001:db8::1/129", Some(6)).is_err());
        assert!(parse_cidr("::ffff:192.0.2.1/128", Some(6)).is_ok());
    }

    #[test]
    fn family_mismatches_are_refused() {
        assert!(parse_cidr("192.0.2.1", Some(6)).is_err());
        assert!(parse_cidr("2001:db8::1", Some(4)).is_err());
    }
}
