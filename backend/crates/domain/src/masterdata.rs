//! Rules for master data (E04): format checks for the identifiers and values of the company, business partners and
//! articles. Pure functions without I/O; the HTTP layer reports violations per field.

const MAX_EMAIL_LEN: usize = 254;

/// Basic plausibility check of an email address (`local@domain.tld`, no whitespace). Deliverability is not checked.
pub fn is_valid_email(value: &str) -> bool {
    value.len() <= MAX_EMAIL_LEN
        && !value.contains(char::is_whitespace)
        && value
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'))
}

/// IBAN without spaces in upper case, as stored; `None` if the value is not a valid IBAN (length, characters,
/// ISO 7064 mod 97-10 check digits). Spaces and lower case in the input are accepted.
pub fn normalize_iban(value: &str) -> Option<String> {
    let iban: String = value
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let bytes = iban.as_bytes();
    let well_formed = (15..=34).contains(&bytes.len())
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..4].iter().all(u8::is_ascii_digit)
        && bytes[4..].iter().all(u8::is_ascii_alphanumeric);
    if !well_formed {
        return None;
    }
    // Move the first four characters to the end, map letters to 10..=35 and compute the remainder modulo 97.
    let remainder = bytes[4..]
        .iter()
        .chain(&bytes[..4])
        .try_fold(0u32, |acc, &byte| {
            let digit = char::from(byte).to_digit(36)?;
            Some(if digit >= 10 {
                (acc * 100 + digit) % 97
            } else {
                (acc * 10 + digit) % 97
            })
        })?;
    (remainder == 1).then_some(iban)
}

/// BIC/SWIFT code: 4 letters (bank), 2 letters (country), 2 alphanumerics (location), optional 3 alphanumerics.
pub fn is_valid_bic(value: &str) -> bool {
    let bytes = value.as_bytes();
    matches!(bytes.len(), 8 | 11)
        && bytes[..6].iter().all(u8::is_ascii_uppercase)
        && bytes[6..]
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Check digit of a German USt-IdNr. (`DE` plus nine digits, ISO 7064 MOD 11,10). The format check alone accepts
/// any nine digits; this one catches typos. `None` for numbers of other countries.
pub fn german_vat_checksum_valid(value: &str) -> Option<bool> {
    let digits = value.strip_prefix("DE")?;
    if digits.len() != 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Some(false);
    }
    let digits: Vec<u32> = digits.bytes().map(|b| u32::from(b - b'0')).collect();
    let mut product = 10;
    for digit in &digits[..8] {
        let mut sum = (digit + product) % 10;
        if sum == 0 {
            sum = 10;
        }
        product = (2 * sum) % 11;
    }
    let check = match 11 - product {
        10 => 0,
        n => n,
    };
    Some(check == digits[8])
}

/// Format of a VAT identification number (USt-IdNr.): ISO country prefix plus 2 to 12 alphanumerics, for `DE`
/// exactly nine digits. Whether the number exists is checked separately (E04-07).
pub fn is_valid_vat_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 4 || !bytes[..2].iter().all(u8::is_ascii_uppercase) {
        return false;
    }
    let rest = &bytes[2..];
    if bytes.starts_with(b"DE") {
        rest.len() == 9 && rest.iter().all(u8::is_ascii_digit)
    } else {
        rest.len() <= 12
            && rest
                .iter()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    }
}

/// Colour as `#rrggbb`.
pub fn is_valid_hex_color(value: &str) -> bool {
    value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// ISO 4217 currency code format (three upper-case letters).
pub fn is_valid_currency(value: &str) -> bool {
    value.len() == 3 && value.bytes().all(|b| b.is_ascii_uppercase())
}

/// ISO 3166-1 alpha-2 country code format (two upper-case letters).
pub fn is_valid_country(value: &str) -> bool {
    value.len() == 2 && value.bytes().all(|b| b.is_ascii_uppercase())
}

/// A decimal number parsed from its string form (amounts are never floats): `units / 10^scale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decimal {
    pub units: i128,
    pub scale: u32,
}

impl Decimal {
    /// Parses `[-]digits[.digits]` with at most `max_scale` fractional digits and at most 18 digits in total.
    pub fn parse(value: &str, max_scale: u32) -> Option<Self> {
        let (negative, unsigned) = match value.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, value),
        };
        let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
        let well_formed = !integer.is_empty()
            && digits(integer)
            && digits(fraction)
            && (unsigned.find('.').is_none() || !fraction.is_empty());
        let scale = u32::try_from(fraction.len()).ok()?;
        if !well_formed || scale > max_scale || integer.len() + fraction.len() > 18 {
            return None;
        }
        let units: i128 = format!("{integer}{fraction}").parse().ok()?;
        Some(Self {
            units: if negative { -units } else { units },
            scale,
        })
    }

    pub fn is_negative(&self) -> bool {
        self.units < 0
    }

    /// Whether the value is at most `limit` (a whole number).
    pub fn at_most(&self, limit: i128) -> bool {
        self.units <= limit * 10i128.pow(self.scale)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn german_vat_ids_have_a_check_digit() {
        use super::german_vat_checksum_valid as check;
        assert_eq!(check("DE136695976"), Some(true));
        assert_eq!(check("DE136695977"), Some(false));
        assert_eq!(check("DE12345"), Some(false));
        assert_eq!(check("ATU12345678"), None);
    }

    use super::*;

    #[test]
    fn iban_is_normalised_and_checked() {
        assert_eq!(
            normalize_iban("de89 3704 0044 0532 0130 00").as_deref(),
            Some("DE89370400440532013000")
        );
        assert_eq!(
            normalize_iban("GB82WEST12345698765432").as_deref(),
            Some("GB82WEST12345698765432")
        );
        for invalid in [
            "",
            "DE89370400440532013001",
            "DE8937040044053201300",
            "1289370400440532013000",
            "DE89370400440532013000000000000000000",
            "DE89-3704-0044-0532-0130-00",
        ] {
            assert_eq!(normalize_iban(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn bic_has_eight_or_eleven_characters() {
        for valid in ["COBADEFF", "COBADEFFXXX", "DEUTDE8EP12"] {
            assert!(is_valid_bic(valid), "{valid}");
        }
        for invalid in [
            "",
            "COBADEF",
            "COBADEFFXX",
            "cobadeff",
            "1OBADEFF",
            "COBADEFF-XX",
        ] {
            assert!(!is_valid_bic(invalid), "{invalid}");
        }
    }

    #[test]
    fn vat_id_needs_a_country_prefix() {
        for valid in [
            "DE123456789",
            "ATU12345678",
            "FR12345678901",
            "NL123456789B01",
        ] {
            assert!(is_valid_vat_id(valid), "{valid}");
        }
        for invalid in [
            "",
            "DE12345678",
            "DE1234567890",
            "DE12345678X",
            "123456789",
            "de123456789",
            "AT",
            "ATU12345678901234",
        ] {
            assert!(!is_valid_vat_id(invalid), "{invalid}");
        }
    }

    #[test]
    fn colour_country_and_currency_formats() {
        assert!(is_valid_hex_color("#1a2B3c"));
        assert!(!is_valid_hex_color("1a2b3c"));
        assert!(!is_valid_hex_color("#1a2b3"));
        assert!(!is_valid_hex_color("#ggg000"));
        assert!(
            is_valid_currency("EUR") && !is_valid_currency("eur") && !is_valid_currency("EURO")
        );
        assert!(is_valid_country("DE") && !is_valid_country("D") && !is_valid_country("de"));
    }

    #[test]
    fn email_plausibility() {
        assert!(is_valid_email("a@example.com"));
        for invalid in [
            "",
            "a@example",
            "@example.com",
            "a b@example.com",
            "example.com",
        ] {
            assert!(!is_valid_email(invalid), "{invalid}");
        }
        assert!(!is_valid_email(&format!("{}@example.com", "a".repeat(250))));
    }

    #[test]
    fn decimals_are_parsed_exactly() {
        assert_eq!(
            Decimal::parse("19.5", 2),
            Some(Decimal {
                units: 195,
                scale: 1
            })
        );
        assert_eq!(
            Decimal::parse("-0.0125", 4),
            Some(Decimal {
                units: -125,
                scale: 4
            })
        );
        assert_eq!(Decimal::parse("7", 2), Some(Decimal { units: 7, scale: 0 }));
        for invalid in [
            "",
            ".5",
            "5.",
            "1,5",
            "+1",
            "1e3",
            "--1",
            "1.234",
            " 1",
            "1234567890123456789",
        ] {
            assert_eq!(Decimal::parse(invalid, 2), None, "{invalid}");
        }
        assert!(Decimal::parse("-1", 2).unwrap().is_negative());
        assert!(!Decimal::parse("0", 2).unwrap().is_negative());
    }

    #[test]
    fn decimal_limits_respect_the_scale() {
        let at_most_100 = |value| Decimal::parse(value, 2).unwrap().at_most(100);
        assert!(at_most_100("100") && at_most_100("100.00") && at_most_100("99.99"));
        assert!(!at_most_100("100.01") && !at_most_100("101"));
    }
}
