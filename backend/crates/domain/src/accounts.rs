//! Chart of accounts (E06-01): account types, the rules for account numbers and the bundled standard charts SKR03
//! and SKR04.
//!
//! The standard charts are data, not code: `data/skr03.csv` and `data/skr04.csv` (`number;type;name` per line) are
//! embedded into the binary. They are a selection of the accounts a small business uses, not the complete DATEV
//! charts; further accounts are added by the user. A tax advisor has to review them (`docs/compliance.md`).

use std::sync::OnceLock;

/// Shortest and longest account number (DATEV: 4 to 8 digits; leading zeros are significant, so numbers are text).
pub const MIN_NUMBER_LEN: usize = 4;
pub const MAX_NUMBER_LEN: usize = 8;
/// Longest account name.
pub const MAX_NAME_LEN: usize = 200;

/// Is `number` a valid account number: 4 to 8 ASCII digits?
pub fn is_valid_number(number: &str) -> bool {
    (MIN_NUMBER_LEN..=MAX_NUMBER_LEN).contains(&number.len())
        && number.bytes().all(|b| b.is_ascii_digit())
}

/// The side of an account on which it normally has its balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceSide {
    Debit,
    Credit,
}

/// The kind of an account (Kontoart). It decides where the account appears in the reports and on which side its
/// balance normally lies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AccountType {
    /// Assets (Aktiva): fixed assets, receivables, bank, cash, input VAT.
    Asset,
    /// Liabilities (Passiva): payables, provisions, output VAT.
    Liability,
    /// Equity (Eigenkapital), including private withdrawals and contributions.
    Equity,
    /// Revenue (Erträge, Erlöse).
    Revenue,
    /// Expenses (Aufwendungen).
    Expense,
    /// Carry-forward and statistical accounts (class 9): not part of the balance sheet or the profit and loss.
    Statistical,
}

impl AccountType {
    pub const ALL: [AccountType; 6] = [
        AccountType::Asset,
        AccountType::Liability,
        AccountType::Equity,
        AccountType::Revenue,
        AccountType::Expense,
        AccountType::Statistical,
    ];

    /// The code of the type in the API and in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            AccountType::Asset => "asset",
            AccountType::Liability => "liability",
            AccountType::Equity => "equity",
            AccountType::Revenue => "revenue",
            AccountType::Expense => "expense",
            AccountType::Statistical => "statistical",
        }
    }

    pub fn from_name(name: &str) -> Option<AccountType> {
        AccountType::ALL.into_iter().find(|t| t.as_str() == name)
    }

    /// The side on which the balance normally lies; `None` for statistical accounts.
    pub const fn normal_side(self) -> Option<BalanceSide> {
        match self {
            AccountType::Asset | AccountType::Expense => Some(BalanceSide::Debit),
            AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
                Some(BalanceSide::Credit)
            }
            AccountType::Statistical => None,
        }
    }
}

/// A bundled standard chart of accounts (Standardkontenrahmen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StandardChart {
    Skr03,
    Skr04,
}

impl StandardChart {
    pub const ALL: [StandardChart; 2] = [StandardChart::Skr03, StandardChart::Skr04];

    /// The code of the chart in the API and in the database.
    pub const fn as_str(self) -> &'static str {
        match self {
            StandardChart::Skr03 => "skr03",
            StandardChart::Skr04 => "skr04",
        }
    }

    pub fn from_name(name: &str) -> Option<StandardChart> {
        StandardChart::ALL.into_iter().find(|c| c.as_str() == name)
    }

    /// The other standard chart; the two are never mixed in one tenant.
    pub const fn other(self) -> StandardChart {
        match self {
            StandardChart::Skr03 => StandardChart::Skr04,
            StandardChart::Skr04 => StandardChart::Skr03,
        }
    }

    /// The accounts of the chart, ordered by number.
    pub fn accounts(self) -> &'static [StandardAccount] {
        static SKR03: OnceLock<Vec<StandardAccount>> = OnceLock::new();
        static SKR04: OnceLock<Vec<StandardAccount>> = OnceLock::new();
        match self {
            StandardChart::Skr03 => SKR03.get_or_init(|| parse(include_str!("../data/skr03.csv"))),
            StandardChart::Skr04 => SKR04.get_or_init(|| parse(include_str!("../data/skr04.csv"))),
        }
    }
}

/// An account of a standard chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StandardAccount {
    pub number: &'static str,
    pub account_type: AccountType,
    pub name: &'static str,
}

/// Reads `number;type;name` lines. The data is embedded at compile time and checked by the tests, so a malformed
/// line is a programming error.
fn parse(source: &'static str) -> Vec<StandardAccount> {
    source
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.splitn(3, ';');
            let (Some(number), Some(kind), Some(name)) = (parts.next(), parts.next(), parts.next())
            else {
                panic!("malformed line in a bundled chart of accounts: {line}");
            };
            let Some(account_type) = AccountType::from_name(kind) else {
                panic!("unknown account type in a bundled chart of accounts: {line}");
            };
            StandardAccount {
                number,
                account_type,
                name,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn numbers_are_four_to_eight_digits() {
        for valid in ["0400", "1200", "10000", "12345678"] {
            assert!(is_valid_number(valid), "{valid}");
        }
        for invalid in [
            "",
            "120",
            "123456789",
            "12a0",
            " 1200",
            "12 00",
            "１２００",
            "-1200",
        ] {
            assert!(!is_valid_number(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn types_round_trip_through_their_codes() {
        for account_type in AccountType::ALL {
            assert_eq!(
                AccountType::from_name(account_type.as_str()),
                Some(account_type)
            );
        }
        assert_eq!(AccountType::from_name("Asset"), None);
        for chart in StandardChart::ALL {
            assert_eq!(StandardChart::from_name(chart.as_str()), Some(chart));
            assert_eq!(chart.other().other(), chart);
            assert_ne!(chart.other(), chart);
        }
    }

    #[test]
    fn the_normal_side_follows_the_type() {
        assert_eq!(AccountType::Asset.normal_side(), Some(BalanceSide::Debit));
        assert_eq!(AccountType::Expense.normal_side(), Some(BalanceSide::Debit));
        for credit in [
            AccountType::Liability,
            AccountType::Equity,
            AccountType::Revenue,
        ] {
            assert_eq!(credit.normal_side(), Some(BalanceSide::Credit));
        }
        assert_eq!(AccountType::Statistical.normal_side(), None);
    }

    #[test]
    fn bundled_charts_are_well_formed() {
        for chart in StandardChart::ALL {
            let accounts = chart.accounts();
            assert!(accounts.len() > 80, "{chart:?} has {}", accounts.len());
            let mut seen = HashSet::new();
            let mut previous = "";
            for account in accounts {
                let context = format!("{chart:?} {}", account.number);
                assert!(is_valid_number(account.number), "{context}");
                assert!(seen.insert(account.number), "duplicate {context}");
                assert!(account.number > previous, "not sorted: {context}");
                previous = account.number;
                assert_eq!(account.name, account.name.trim(), "{context}");
                assert!(
                    !account.name.is_empty() && account.name.chars().count() <= MAX_NAME_LEN,
                    "{context}"
                );
                assert!(!account.name.contains(';'), "{context}");
            }
        }
    }

    #[test]
    fn bundled_charts_use_every_account_type() {
        for chart in StandardChart::ALL {
            for account_type in AccountType::ALL {
                assert!(
                    chart
                        .accounts()
                        .iter()
                        .any(|account| account.account_type == account_type),
                    "{chart:?} has no {account_type:?} account"
                );
            }
        }
    }

    fn find(chart: StandardChart, number: &str) -> StandardAccount {
        *chart
            .accounts()
            .iter()
            .find(|account| account.number == number)
            .unwrap_or_else(|| panic!("{chart:?} has no account {number}"))
    }

    #[test]
    fn the_accounts_of_the_vat_cases_exist() {
        // Bank, receivables, payables, revenue 19 %/7 %, input and output VAT, small business (§ 19 UStG).
        for (number, account_type) in [
            ("1200", AccountType::Asset),
            ("1400", AccountType::Asset),
            ("1600", AccountType::Liability),
            ("1576", AccountType::Asset),
            ("1776", AccountType::Liability),
            ("8400", AccountType::Revenue),
            ("8300", AccountType::Revenue),
            ("8195", AccountType::Revenue),
            ("8337", AccountType::Revenue),
            ("8125", AccountType::Revenue),
            ("8120", AccountType::Revenue),
        ] {
            assert_eq!(
                find(StandardChart::Skr03, number).account_type,
                account_type,
                "SKR03 {number}"
            );
        }
        for (number, account_type) in [
            ("1800", AccountType::Asset),
            ("1200", AccountType::Asset),
            ("3300", AccountType::Liability),
            ("1406", AccountType::Asset),
            ("3806", AccountType::Liability),
            ("4400", AccountType::Revenue),
            ("4300", AccountType::Revenue),
            ("4185", AccountType::Revenue),
            ("4337", AccountType::Revenue),
            ("4125", AccountType::Revenue),
            ("4120", AccountType::Revenue),
        ] {
            assert_eq!(
                find(StandardChart::Skr04, number).account_type,
                account_type,
                "SKR04 {number}"
            );
        }
        assert_eq!(find(StandardChart::Skr03, "1200").name, "Bank");
        assert_eq!(find(StandardChart::Skr04, "1800").name, "Bank");
    }

    #[test]
    fn the_account_class_matches_the_type() {
        // The first digit is the account class. The classes with a fixed meaning are checked per chart.
        for account in StandardChart::Skr03.accounts() {
            let expected: &[AccountType] = match &account.number[..1] {
                "0" | "1" => &[
                    AccountType::Asset,
                    AccountType::Liability,
                    AccountType::Equity,
                ],
                "2" => &[AccountType::Expense, AccountType::Revenue],
                "3" | "4" => &[AccountType::Expense, AccountType::Asset],
                "8" => &[AccountType::Revenue],
                "9" => &[AccountType::Statistical],
                other => panic!("unexpected SKR03 class {other}"),
            };
            assert!(
                expected.contains(&account.account_type),
                "SKR03 {} is {:?}",
                account.number,
                account.account_type
            );
        }
        for account in StandardChart::Skr04.accounts() {
            let expected: &[AccountType] = match &account.number[..1] {
                "0" | "1" => &[AccountType::Asset],
                "2" => &[AccountType::Equity],
                "3" => &[AccountType::Liability],
                "4" => &[AccountType::Revenue],
                "5" | "6" => &[AccountType::Expense],
                "7" => &[AccountType::Expense, AccountType::Revenue],
                "9" => &[AccountType::Statistical],
                other => panic!("unexpected SKR04 class {other}"),
            };
            assert!(
                expected.contains(&account.account_type),
                "SKR04 {} is {:?}",
                account.number,
                account.account_type
            );
        }
    }
}
