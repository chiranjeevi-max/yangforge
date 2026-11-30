//! Exact MAC address parsing and canonical rendering.

/// A parsed MAC address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mac {
    /// Six octets.
    pub octets: [u8; 6],
}

/// Why a MAC address did not parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacError {
    /// Octet index, or the separator position.
    pub at: usize,
    /// Human-readable reason.
    pub message: String,
}

impl Mac {
    /// Whether the group bit is set.
    pub const fn is_multicast(self) -> bool {
        self.octets[0] & 1 != 0
    }

    /// Uppercase colon-separated canonical form.
    pub fn canonical(self) -> String {
        let mut out = String::with_capacity(17);
        for (index, octet) in self.octets.iter().enumerate() {
            if index > 0 {
                out.push(':');
            }
            out.push_str(&format!("{octet:02X}"));
        }
        out
    }
}

/// Parses six colon- or hyphen-separated hex octets.
pub fn parse_mac(text: &str) -> Result<Mac, MacError> {
    let separator = if text.contains(':') {
        ':'
    } else if text.contains('-') {
        '-'
    } else {
        return Err(MacError {
            at: 0,
            message: "a MAC address needs `:` or `-` separators".to_string(),
        });
    };
    if text.contains(':') && text.contains('-') {
        return Err(MacError {
            at: 0,
            message: "a MAC address may not mix separators".to_string(),
        });
    }
    let parts: Vec<&str> = text.split(separator).collect();
    if parts.len() != 6 {
        return Err(MacError {
            at: 0,
            message: "a MAC address has six octets".to_string(),
        });
    }
    let mut octets = [0u8; 6];
    for (index, part) in parts.iter().enumerate() {
        if part.len() != 2 || !part.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(MacError {
                at: index,
                message: "an octet is exactly two hexadecimal digits".to_string(),
            });
        }
        octets[index] = u8::from_str_radix(part, 16).map_err(|_| MacError {
            at: index,
            message: "octet is not a hexadecimal number".to_string(),
        })?;
    }
    Ok(Mac { octets })
}

#[cfg(test)]
mod tests {
    use super::parse_mac;

    #[test]
    fn colon_and_hyphen_forms_parse() {
        let result = parse_mac("00:1a:2b:3c:4d:5e");
        assert!(result.is_ok());
        let Ok(mac) = result else { return };
        assert!(!mac.is_multicast());
        assert_eq!(mac.canonical(), "00:1A:2B:3C:4D:5E");
        let hyphen = parse_mac("00-1A-2B-3C-4D-5E");
        assert!(hyphen.is_ok());
        let Ok(hyphen) = hyphen else { return };
        assert_eq!(mac, hyphen);
    }

    #[test]
    fn multicast_and_malformed_forms_are_exact() {
        let multicast = parse_mac("01:00:5e:00:00:01");
        assert!(multicast.is_ok());
        let Ok(multicast) = multicast else { return };
        assert!(multicast.is_multicast());
        assert!(parse_mac("00:1a:2b:3c:4d").is_err());
        assert!(parse_mac("00:1a:2b:3c:4d:5g").is_err());
        assert!(parse_mac("00:1a-2b:3c:4d:5e").is_err());
        assert!(parse_mac("001a2b3c4d5e").is_err());
    }
}
