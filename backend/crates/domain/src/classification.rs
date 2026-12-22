//! Classification of bookings (E06-02): a hybrid of a deterministic rule engine and a statistical proposal model.
//!
//! * The rule engine ([`classify`]) runs only rules that a person has created or approved. The same input and rules
//!   always give the same result, and every posting records the rule that applied to it.
//! * The proposal model ([`propose`]) learns from the bookings people make, in particular from their corrections of the
//!   engine: it counts word n-grams of counterparty and booking text and proposes a rule when the bookings containing
//!   an n-gram mostly go to the same accounts. A proposal never classifies anything until a person approves it.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use time::OffsetDateTime;
use uuid::Uuid;

/// Longest pattern of a rule, in words.
pub const MAX_PATTERN_WORDS: usize = 5;
/// Longest n-gram the proposal model considers.
const MINED_WORDS: usize = 3;
/// Bookings with the same accounts needed before a rule is proposed.
pub const MIN_SUPPORT: usize = 3;
/// Share of the bookings containing the pattern that must have these accounts.
pub const MIN_CONFIDENCE_PERCENT: usize = 80;

/// Words that say nothing about the accounts: articles and prepositions, document words, legal forms and months.
const STOP_WORDS: &[&str] = &[
    "am",
    "an",
    "auf",
    "bei",
    "das",
    "dem",
    "den",
    "der",
    "des",
    "die",
    "ein",
    "eine",
    "für",
    "im",
    "in",
    "mit",
    "oder",
    "und",
    "von",
    "vom",
    "zu",
    "zum",
    "zur",
    "and",
    "at",
    "for",
    "of",
    "on",
    "the",
    "to",
    "beleg",
    "invoice",
    "monat",
    "no",
    "nr",
    "re",
    "rechnung",
    "rg",
    "ag",
    "co",
    "ek",
    "ev",
    "gbr",
    "gmbh",
    "inc",
    "kg",
    "ltd",
    "mbh",
    "ohg",
    "se",
    "ug",
    "januar",
    "februar",
    "märz",
    "april",
    "mai",
    "juni",
    "juli",
    "august",
    "september",
    "oktober",
    "november",
    "dezember",
    "january",
    "february",
    "march",
    "may",
    "june",
    "july",
    "october",
    "december",
];

/// The normalised words of a text: lower case, split at everything that is not a letter or digit, without single
/// characters, numbers (invoice numbers, dates) and stop words.
pub fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| {
            word.chars().count() > 1
                && !word.chars().all(|c| c.is_numeric())
                && !STOP_WORDS.contains(word)
        })
        .map(str::to_owned)
        .collect()
}

/// The normalised form of a rule pattern (1 to [`MAX_PATTERN_WORDS`] words); `None` if nothing usable remains.
pub fn pattern_from(input: &str) -> Option<String> {
    let words = words(input);
    (1..=MAX_PATTERN_WORDS)
        .contains(&words.len())
        .then(|| words.join(" "))
}

/// What a booking is about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subject {
    counterparty: Vec<String>,
    text: Vec<String>,
}

impl Subject {
    pub fn new(counterparty: Option<&str>, text: &str) -> Self {
        Self {
            counterparty: counterparty.map(words).unwrap_or_default(),
            text: words(text),
        }
    }

    /// All distinct words (used to find similar bookings).
    pub fn words(&self) -> BTreeSet<&str> {
        self.counterparty
            .iter()
            .chain(&self.text)
            .map(String::as_str)
            .collect()
    }

    /// Whether the words of `pattern` occur next to each other in the counterparty or in the text.
    pub fn contains(&self, pattern: &str) -> bool {
        occurs(&self.counterparty, pattern) || occurs(&self.text, pattern)
    }

    fn n_grams(&self) -> BTreeSet<String> {
        [&self.counterparty, &self.text]
            .into_iter()
            .flat_map(|words| (1..=MINED_WORDS).flat_map(|size| words.windows(size)))
            .map(|window| window.join(" "))
            .collect()
    }
}

fn occurs(words: &[String], pattern: &str) -> bool {
    let pattern: Vec<&str> = pattern.split(' ').collect();
    words
        .windows(pattern.len())
        .any(|window| window.iter().zip(&pattern).all(|(a, b)| a == b))
}

fn word_count(pattern: &str) -> usize {
    pattern.split(' ').count()
}

/// An approved rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: Uuid,
    pub pattern: String,
    pub debit: String,
    pub credit: String,
    /// Proposed by the model (and approved) instead of written by a person.
    pub learned: bool,
    /// When the rule was approved.
    pub approved_at: OffsetDateTime,
}

/// The rule that applies, chosen deterministically: the longest pattern wins, then a match in the counterparty, then a
/// manual over a learned rule, then the pattern and the id in alphabetical order.
pub fn classify<'a>(rules: &'a [Rule], subject: &Subject) -> Option<&'a Rule> {
    rules
        .iter()
        .filter(|rule| subject.contains(&rule.pattern))
        .max_by_key(|rule| {
            (
                word_count(&rule.pattern),
                occurs(&subject.counterparty, &rule.pattern),
                !rule.learned,
                Reverse(&rule.pattern),
                Reverse(rule.id),
            )
        })
}

/// A booking a person made: what it was about and the accounts they chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    pub subject: Subject,
    pub debit: String,
    pub credit: String,
    pub recorded_at: OffsetDateTime,
}

/// A rule the model suggests for the accounts of the current booking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proposal {
    pub pattern: String,
    /// Bookings containing the pattern with these accounts.
    pub support: usize,
    /// All bookings containing the pattern.
    pub total: usize,
}

/// Rules to propose after the booking `current`, given `history` (including `current`) and the approved `rules`.
/// Nothing is proposed if the rules already classify the booking as the person did. For a pattern that already has an
/// approved rule, only bookings made after its approval count, so repeated corrections can replace it.
pub fn propose(current: &Observation, history: &[Observation], rules: &[Rule]) -> Vec<Proposal> {
    if classify(rules, &current.subject)
        .is_some_and(|rule| rule.debit == current.debit && rule.credit == current.credit)
    {
        return Vec::new();
    }
    // Several n-grams found in exactly the same bookings say the same: keep the most specific one of each group.
    let mut groups = BTreeMap::new();
    for pattern in current.subject.n_grams() {
        let since = rules
            .iter()
            .find(|rule| rule.pattern == pattern)
            .map(|rule| rule.approved_at);
        let containing: Vec<(usize, &Observation)> = history
            .iter()
            .enumerate()
            .filter(|(_, o)| since.is_none_or(|since| o.recorded_at > since))
            .filter(|(_, o)| o.subject.contains(&pattern))
            .collect();
        let supporting: Vec<usize> = containing
            .iter()
            .filter(|(_, o)| o.debit == current.debit && o.credit == current.credit)
            .map(|(index, _)| *index)
            .collect();
        let (support, total) = (supporting.len(), containing.len());
        if support < MIN_SUPPORT || support * 100 < total * MIN_CONFIDENCE_PERCENT {
            continue;
        }
        let rank = (
            occurs(&current.subject.counterparty, &pattern),
            word_count(&pattern),
            Reverse(pattern.clone()),
        );
        let proposal = Proposal {
            pattern,
            support,
            total,
        };
        let best = groups
            .entry(supporting)
            .or_insert_with(|| (rank.clone(), proposal.clone()));
        if rank > best.0 {
            *best = (rank, proposal);
        }
    }
    let mut proposals: Vec<Proposal> = groups.into_values().map(|(_, proposal)| proposal).collect();
    proposals.sort_by(|a, b| a.pattern.cmp(&b.pattern));
    proposals
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::Duration;

    use super::*;

    fn at(minutes: i64) -> OffsetDateTime {
        OffsetDateTime::UNIX_EPOCH + Duration::minutes(minutes)
    }

    fn rule(id: u128, pattern: &str, debit: &str, learned: bool) -> Rule {
        Rule {
            id: Uuid::from_u128(id),
            pattern: pattern.to_owned(),
            debit: debit.to_owned(),
            credit: "1200".to_owned(),
            learned,
            approved_at: at(0),
        }
    }

    fn booking(counterparty: &str, text: &str, debit: &str, minute: i64) -> Observation {
        Observation {
            subject: Subject::new(Some(counterparty), text),
            debit: debit.to_owned(),
            credit: "1200".to_owned(),
            recorded_at: at(minute),
        }
    }

    fn patterns(proposals: &[Proposal]) -> Vec<&str> {
        proposals.iter().map(|p| p.pattern.as_str()).collect()
    }

    #[test]
    fn words_are_normalised() {
        assert_eq!(
            words("Rechnung Nr. 2026-042: Büro-Miete März für die Muster GmbH"),
            ["büro", "miete", "muster"]
        );
        assert_eq!(
            pattern_from("Deutsche Telekom AG").as_deref(),
            Some("deutsche telekom")
        );
        assert_eq!(pattern_from("Rechnung 4711"), None);
        assert_eq!(pattern_from("eins zwei drei vier fünf sechs"), None);
    }

    #[test]
    fn the_most_specific_rule_wins() {
        let rules = [
            rule(1, "telekom", "4920", false),
            rule(2, "telekom mobilfunk", "4925", true),
            rule(3, "miete", "4210", false),
        ];
        let subject = Subject::new(Some("Telekom Mobilfunk GmbH"), "Miete Router");
        assert_eq!(classify(&rules, &subject).unwrap().debit, "4925");
        let subject = Subject::new(Some("Telekom"), "Miete Router");
        assert_eq!(classify(&rules, &subject).unwrap().debit, "4920");
        assert_eq!(classify(&rules, &Subject::new(None, "Porto")), None);
    }

    #[test]
    fn three_consistent_bookings_lead_to_a_proposal() {
        let history: Vec<Observation> = (1..=3)
            .map(|i| booking("Deutsche Telekom AG", "Mobilfunk", "4920", i))
            .collect();
        assert!(propose(&history[1], &history[..2], &[]).is_empty());
        let proposals = propose(&history[2], &history, &[]);
        // All n-grams occur in the same bookings; the most specific one from the counterparty is kept.
        assert_eq!(patterns(&proposals), ["deutsche telekom"]);
        assert_eq!((proposals[0].support, proposals[0].total), (3, 3));
    }

    #[test]
    fn inconsistent_bookings_are_not_proposed() {
        let mut history = vec![booking("Amazon", "Büromaterial", "4930", 1)];
        history.extend((2..=4).map(|i| booking("Amazon", "Kabel", "4980", i)));
        history.push(booking("Amazon", "Büromaterial", "4930", 5));
        assert!(patterns(&propose(&history[3], &history[..4], &[])).contains(&"kabel"));
        // Only 3 of 5 "amazon" bookings go to 4980: below the confidence threshold.
        let proposals = propose(&history[3], &history, &[]);
        assert_eq!(patterns(&proposals), ["kabel"]);
    }

    #[test]
    fn a_booking_the_rules_get_right_teaches_nothing_new() {
        let history: Vec<Observation> = (1..=3)
            .map(|i| booking("Telekom", "Mobilfunk", "4920", i))
            .collect();
        let rules = [rule(1, "telekom", "4920", false)];
        assert!(propose(&history[2], &history, &rules).is_empty());
    }

    #[test]
    fn repeated_corrections_propose_a_replacement() {
        // Ten bookings followed the rule before it was approved; they do not count against the corrections.
        let mut history: Vec<Observation> = (-10..0)
            .map(|i| booking("Telekom", "Anschluss", "4920", i))
            .collect();
        history.extend((1..=3).map(|i| booking("Telekom", "Anschluss", "4806", i)));
        let rules = [rule(1, "telekom", "4920", false)];
        let proposals = propose(history.last().unwrap(), &history, &rules);
        assert_eq!(patterns(&proposals), ["telekom"]);
        assert_eq!((proposals[0].support, proposals[0].total), (3, 3));
    }

    proptest! {
        /// The engine is deterministic: the order of the rules does not matter.
        #[test]
        fn classification_does_not_depend_on_the_order(
            specs in prop::collection::vec(("(büro|miete|telekom|porto)( (büro|miete))?", any::<bool>()), 0..8),
            text in "((büro|miete|telekom|porto) ){0,4}",
        ) {
            let mut rules: Vec<Rule> = specs
                .iter()
                .enumerate()
                .map(|(i, (pattern, learned))| rule(i as u128, pattern, "4980", *learned))
                .collect();
            let subject = Subject::new(None, &text);
            let chosen = classify(&rules, &subject).map(|r| r.id);
            rules.reverse();
            prop_assert_eq!(classify(&rules, &subject).map(|r| r.id), chosen);
        }
    }
}
