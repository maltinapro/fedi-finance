//! Double-entry postings (E06-02): exact amounts, the balance rule and fiscal periods.
//!
//! Amounts are integer cents (never floats). A journal entry has at least one debit and one credit line, and the sum
//! of the debit amounts equals the sum of the credit amounts. Compound entries (more than two lines) are allowed.

use std::collections::HashSet;

use time::{Date, Month};

use crate::masterdata::Decimal;

/// Upper limit of lines of one entry.
pub const MAX_LINES: usize = 100;

/// Largest amount of a line: 999,999,999,999.99. Even [`MAX_LINES`] of these cannot overflow an `i64`.
pub const MAX_CENTS: i64 = 99_999_999_999_999;

/// Debit (Soll) or credit (Haben).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Debit,
    Credit,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debit => "debit",
            Self::Credit => "credit",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "debit" => Some(Self::Debit),
            "credit" => Some(Self::Credit),
            _ => None,
        }
    }
}

/// One line of a journal entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub account: String,
    pub side: Side,
    /// Positive amount in cents.
    pub cents: i64,
}

/// Why lines do not form a valid entry.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostingError {
    #[error("an entry needs at least two lines")]
    TooFewLines,
    #[error("an entry has at most {MAX_LINES} lines")]
    TooManyLines,
    #[error("every amount must be greater than zero and at most 999999999999.99")]
    InvalidAmount,
    #[error("an entry needs at least one debit and one credit line")]
    MissingSide,
    #[error("account {0} is used on both the debit and the credit side")]
    SameAccountOnBothSides(String),
    #[error("debit ({}) and credit ({}) must be equal", format_cents(*debit), format_cents(*credit))]
    Unbalanced { debit: i64, credit: i64 },
}

/// Parses a positive amount with at most two decimal places (`"119"`, `"119.5"`, `"119.00"`) into cents.
pub fn parse_amount(value: &str) -> Option<i64> {
    let decimal = Decimal::parse(value, 2)?;
    let cents = decimal.units.checked_mul(10i128.pow(2 - decimal.scale))?;
    i64::try_from(cents)
        .ok()
        .filter(|cents| (1..=MAX_CENTS).contains(cents))
}

/// Cents as a decimal string with two places (`11900` is `"119.00"`).
pub fn format_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.unsigned_abs();
    format!("{sign}{}.{:02}", cents / 100, cents % 100)
}

/// Sum of the amounts on one side.
pub fn side_total(lines: &[Line], side: Side) -> i64 {
    lines
        .iter()
        .filter(|line| line.side == side)
        .fold(0, |sum, line| sum.saturating_add(line.cents))
}

/// Checks that the lines form a valid entry: 2 to [`MAX_LINES`] positive amounts, both sides present, no account on
/// both sides, and debit equals credit.
pub fn check_entry(lines: &[Line]) -> Result<(), PostingError> {
    if lines.len() < 2 {
        return Err(PostingError::TooFewLines);
    }
    if lines.len() > MAX_LINES {
        return Err(PostingError::TooManyLines);
    }
    if lines
        .iter()
        .any(|line| !(1..=MAX_CENTS).contains(&line.cents))
    {
        return Err(PostingError::InvalidAmount);
    }
    let accounts = |side| {
        lines
            .iter()
            .filter(move |line| line.side == side)
            .map(|line| line.account.as_str())
    };
    let debit_accounts: HashSet<&str> = accounts(Side::Debit).collect();
    if debit_accounts.is_empty() || accounts(Side::Credit).next().is_none() {
        return Err(PostingError::MissingSide);
    }
    if let Some(account) = accounts(Side::Credit).find(|account| debit_accounts.contains(account)) {
        return Err(PostingError::SameAccountOnBothSides(account.to_owned()));
    }
    let debit = side_total(lines, Side::Debit);
    let credit = side_total(lines, Side::Credit);
    if debit != credit {
        return Err(PostingError::Unbalanced { debit, credit });
    }
    Ok(())
}

/// The account with the largest amount on each side (the first one on a tie). For a compound entry such as
/// "expense + input tax to bank" these are the expense and the bank account; the classification learns from them.
pub fn main_accounts(lines: &[Line]) -> Option<(&str, &str)> {
    let largest = |side| {
        lines
            .iter()
            .filter(|line| line.side == side)
            .reduce(|best, line| if line.cents > best.cents { line } else { best })
            .map(|line| line.account.as_str())
    };
    Some((largest(Side::Debit)?, largest(Side::Credit)?))
}

/// A posting period: the fiscal year (named after the calendar year in which it starts) and the month within it
/// (1 to 12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiscalPeriod {
    pub year: i32,
    pub period: u8,
}

/// The fiscal period of a date for a fiscal year starting in `start_month` (1 to 12; other values count as 1).
pub fn fiscal_period(date: Date, start_month: u8) -> FiscalPeriod {
    let start = valid_start(start_month);
    let month = u8::from(date.month());
    FiscalPeriod {
        year: if month >= start {
            date.year()
        } else {
            date.year() - 1
        },
        period: (month + 12 - start) % 12 + 1,
    }
}

/// First and last day of a period; `None` if the period is not 1 to 12 or the date is out of range.
pub fn period_range(year: i32, period: u8, start_month: u8) -> Option<(Date, Date)> {
    if !(1..=12).contains(&period) {
        return None;
    }
    let offset = valid_start(start_month) - 1 + period - 1;
    let month = Month::try_from(offset % 12 + 1).ok()?;
    let year = year.checked_add(i32::from(offset / 12))?;
    let first = Date::from_calendar_date(year, month, 1).ok()?;
    let last = Date::from_calendar_date(year, month, month.length(year)).ok()?;
    Some((first, last))
}

fn valid_start(start_month: u8) -> u8 {
    if (1..=12).contains(&start_month) {
        start_month
    } else {
        1
    }
}

/// Parses a date written as `YYYY-MM-DD`.
pub fn parse_date(value: &str) -> Option<Date> {
    let bytes = value.as_bytes();
    let shape = bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    if !shape {
        return None;
    }
    let month = Month::try_from(value[5..7].parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(value[..4].parse().ok()?, month, value[8..].parse().ok()?).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn line(account: &str, side: Side, cents: i64) -> Line {
        Line {
            account: account.to_owned(),
            side,
            cents,
        }
    }

    fn date(value: &str) -> Date {
        parse_date(value).unwrap()
    }

    #[test]
    fn amounts_are_parsed_and_formatted_exactly() {
        for (input, cents) in [("119", 11900), ("119.5", 11950), ("0.01", 1)] {
            assert_eq!(parse_amount(input), Some(cents), "{input}");
        }
        for invalid in [
            "",
            "0",
            "0.00",
            "-1",
            "1.001",
            "1,50",
            "1000000000000",
            "abc",
        ] {
            assert_eq!(parse_amount(invalid), None, "{invalid}");
        }
        assert_eq!(format_cents(11950), "119.50");
        assert_eq!(format_cents(5), "0.05");
        assert_eq!(format_cents(-5), "-0.05");
    }

    #[test]
    fn a_compound_entry_balances() {
        let lines = [
            line("4920", Side::Debit, 10_000),
            line("1576", Side::Debit, 1_900),
            line("1200", Side::Credit, 11_900),
        ];
        assert_eq!(check_entry(&lines), Ok(()));
        assert_eq!(main_accounts(&lines), Some(("4920", "1200")));
    }

    #[test]
    fn invalid_entries_are_refused() {
        assert_eq!(
            check_entry(&[line("1200", Side::Debit, 1)]),
            Err(PostingError::TooFewLines)
        );
        assert_eq!(
            check_entry(&[line("1200", Side::Debit, 1), line("1000", Side::Debit, 1)]),
            Err(PostingError::MissingSide)
        );
        assert_eq!(
            check_entry(&[line("1200", Side::Debit, 0), line("1000", Side::Credit, 0)]),
            Err(PostingError::InvalidAmount)
        );
        assert_eq!(
            check_entry(&[line("1200", Side::Debit, 1), line("1200", Side::Credit, 1)]),
            Err(PostingError::SameAccountOnBothSides("1200".to_owned()))
        );
        let unbalanced = check_entry(&[
            line("1200", Side::Debit, 100),
            line("1000", Side::Credit, 99),
        ])
        .unwrap_err();
        assert_eq!(
            unbalanced.to_string(),
            "debit (1.00) and credit (0.99) must be equal"
        );
    }

    #[test]
    fn periods_follow_the_start_of_the_fiscal_year() {
        assert_eq!(
            fiscal_period(date("2026-03-31"), 1),
            FiscalPeriod {
                year: 2026,
                period: 3
            }
        );
        // Fiscal year July to June: June 2027 is period 12 of the year 2026.
        assert_eq!(
            fiscal_period(date("2027-06-30"), 7),
            FiscalPeriod {
                year: 2026,
                period: 12
            }
        );
        assert_eq!(
            period_range(2027, 8, 7),
            Some((date("2028-02-01"), date("2028-02-29")))
        );
        assert_eq!(period_range(2026, 13, 1), None);
    }

    #[test]
    fn dates_must_be_iso_dates() {
        assert!(parse_date("2028-02-29").is_some());
        for invalid in [
            "2026-02-29",
            "2026-1-01",
            "20260101",
            "01.02.2026",
            "+026-01-01",
        ] {
            assert_eq!(parse_date(invalid), None, "{invalid}");
        }
    }

    /// Lines of one side that add up to `total`: `total` is split at the given cut points.
    fn split(total: i64, cuts: &[i64], side: Side, first_account: u32) -> Vec<Line> {
        let mut points: Vec<i64> = cuts.iter().map(|cut| cut % total).collect();
        points.extend([0, total]);
        points.sort_unstable();
        points.dedup();
        points
            .windows(2)
            .enumerate()
            .map(|(index, pair)| {
                let account = first_account + u32::try_from(index).unwrap();
                line(&account.to_string(), side, pair[1] - pair[0])
            })
            .collect()
    }

    fn amounts() -> impl Strategy<Value = i64> {
        1..=MAX_CENTS
    }

    proptest! {
        /// Every split of a total into debit and credit lines is balanced and accepted.
        #[test]
        fn balanced_entries_are_accepted(
            total in amounts(),
            debit_cuts in prop::collection::vec(0..=MAX_CENTS, 0..20),
            credit_cuts in prop::collection::vec(0..=MAX_CENTS, 0..20),
        ) {
            let mut lines = split(total, &debit_cuts, Side::Debit, 1000);
            lines.extend(split(total, &credit_cuts, Side::Credit, 2000));
            prop_assert_eq!(check_entry(&lines), Ok(()));
            prop_assert_eq!(side_total(&lines, Side::Debit), total);
            prop_assert_eq!(side_total(&lines, Side::Credit), total);
        }

        /// Accepted entries always have equal debit and credit totals, whatever the input.
        #[test]
        fn accepted_entries_balance(
            raw in prop::collection::vec((any::<bool>(), 0u32..6, 0i64..5), 0..8),
        ) {
            let lines: Vec<Line> = raw
                .iter()
                .map(|(debit, account, cents)| {
                    let side = if *debit { Side::Debit } else { Side::Credit };
                    line(&(1000 + account).to_string(), side, *cents)
                })
                .collect();
            if check_entry(&lines).is_ok() {
                prop_assert_eq!(side_total(&lines, Side::Debit), side_total(&lines, Side::Credit));
            }
        }

        /// Changing one amount of a balanced entry unbalances it.
        #[test]
        fn a_changed_amount_is_refused(
            total in 2..=MAX_CENTS - 1,
            cuts in prop::collection::vec(0..=MAX_CENTS, 0..10),
            delta in prop_oneof![Just(-1i64), Just(1i64)],
        ) {
            let mut lines = split(total, &cuts, Side::Debit, 1000);
            lines.push(line("9000", Side::Credit, total + delta));
            prop_assert!(
                matches!(check_entry(&lines), Err(PostingError::Unbalanced { .. })),
                "{:?}",
                lines
            );
        }

        #[test]
        fn amounts_round_trip(cents in amounts()) {
            prop_assert_eq!(parse_amount(&format_cents(cents)), Some(cents));
        }

        /// Every date lies in the range of its own period.
        #[test]
        fn a_date_is_within_its_period(
            year in 1990i32..2100,
            ordinal in 1u16..=365,
            start_month in 1u8..=12,
        ) {
            let day = Date::from_ordinal_date(year, ordinal).unwrap();
            let period = fiscal_period(day, start_month);
            let (first, last) = period_range(period.year, period.period, start_month).unwrap();
            prop_assert!(first <= day && day <= last);
        }
    }
}
