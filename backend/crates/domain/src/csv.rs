//! Minimal CSV reading and writing for the partner import and export (E04-08): RFC 4180 quoting, a delimiter that
//! is detected from the header line (`;` as Excel writes it in Germany, `,` or tab) and protection against
//! spreadsheet formula injection when writing.

/// Why a file could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CsvError {
    /// A quoted field is not closed.
    UnterminatedQuote { line: usize },
}

/// The delimiter used by the header line: the one of `;`, `,` and tab that occurs most often outside quotes
/// (`;` wins ties, as it is the usual choice for German locales).
pub fn detect_delimiter(text: &str) -> char {
    let header = text.trim_start_matches('\u{feff}');
    let mut counts = [(';', 0_usize), (',', 0), ('\t', 0)];
    let mut quoted = false;
    for c in header.chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' | '\r' if !quoted => break,
            _ if !quoted => {
                if let Some(entry) = counts.iter_mut().find(|(d, _)| *d == c) {
                    entry.1 += 1;
                }
            }
            _ => {}
        }
    }
    counts
        .iter()
        .max_by_key(|(d, n)| (*n, *d == ';'))
        .map_or(';', |(d, _)| *d)
}

/// Parses `text` into records. Fully empty lines are skipped; a byte order mark is ignored. Each record carries its
/// 1-based line number in the file (the line where it starts) for error reports.
pub fn parse(text: &str, delimiter: char) -> Result<Vec<(usize, Vec<String>)>, CsvError> {
    let mut records = Vec::new();
    let mut record: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut was_quoted = false;
    let mut line = 1;
    let mut start = 1;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();

    let finish_record =
        |record: &mut Vec<String>, field: &mut String, was_quoted: &mut bool, start: usize| {
            record.push(std::mem::take(field));
            let empty = record.len() == 1 && record[0].is_empty() && !*was_quoted;
            *was_quoted = false;
            if empty {
                record.clear();
                None
            } else {
                Some((start, std::mem::take(record)))
            }
        };

    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    field.push('\n');
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                quoted = true;
                was_quoted = true;
            }
            c if c == delimiter => {
                record.push(std::mem::take(&mut field));
                was_quoted = true; // a delimiter makes the line non-empty
            }
            '\r' => {}
            '\n' => {
                if let Some(done) = finish_record(&mut record, &mut field, &mut was_quoted, start) {
                    records.push(done);
                }
                line += 1;
                start = line;
            }
            _ => field.push(c),
        }
    }
    if quoted {
        return Err(CsvError::UnterminatedQuote { line: start });
    }
    if let Some(done) = finish_record(&mut record, &mut field, &mut was_quoted, start) {
        records.push(done);
    }
    Ok(records)
}

/// A cell that a spreadsheet would interpret as a formula gets a leading `'`.
fn defuse(cell: &str) -> String {
    if cell.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{cell}")
    } else {
        cell.to_owned()
    }
}

/// Reverses [`defuse`] when reading a file written by this application.
pub fn refuse(cell: &str) -> &str {
    match cell.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@', '\t', '\r']) => rest,
        _ => cell,
    }
}

/// One record as a line (without line break), quoted where needed and safe against formula injection.
pub fn write_record<'a>(fields: impl IntoIterator<Item = &'a str>, delimiter: char) -> String {
    fields
        .into_iter()
        .map(|field| {
            let field = defuse(field);
            if field.contains([delimiter, '"', '\n', '\r']) {
                format!("\"{}\"", field.replace('"', "\"\""))
            } else {
                field
            }
        })
        .collect::<Vec<_>>()
        .join(&delimiter.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, delimiter: char) -> Vec<Vec<String>> {
        parse(text, delimiter)
            .unwrap()
            .into_iter()
            .map(|(_, r)| r)
            .collect()
    }

    #[test]
    fn the_delimiter_comes_from_the_header() {
        assert_eq!(detect_delimiter("name;city\nA;B"), ';');
        assert_eq!(detect_delimiter("name,city,email\nA,B,C"), ',');
        assert_eq!(detect_delimiter("name\tcity\n"), '\t');
        assert_eq!(detect_delimiter("\"a;b;c\",d\n"), ',');
        assert_eq!(detect_delimiter("name\n"), ';');
        assert_eq!(detect_delimiter("\u{feff}a,b\n"), ',');
    }

    #[test]
    fn records_are_split_and_unquoted() {
        let text = "\u{feff}name;note\r\n\"Müller; \"\"Sohn\"\"\";\"two\nlines\"\r\n\r\nB;\r\n";
        assert_eq!(
            rows(text, ';'),
            [
                vec!["name", "note"],
                vec!["Müller; \"Sohn\"", "two\nlines"],
                vec!["B", ""],
            ]
        );
    }

    #[test]
    fn line_numbers_point_at_the_start_of_a_record() {
        let parsed = parse("h\n\"a\nb\"\n\nc", ',').unwrap();
        let lines: Vec<_> = parsed.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [1, 2, 5]);
    }

    #[test]
    fn unterminated_quotes_are_reported() {
        assert_eq!(
            parse("a\n\"b", ';'),
            Err(CsvError::UnterminatedQuote { line: 2 })
        );
    }

    #[test]
    fn formulas_are_defused_and_restored() {
        let line = write_record(["=1+1", "a;b", "say \"hi\"", "plain"], ';');
        assert_eq!(line, "'=1+1;\"a;b\";\"say \"\"hi\"\"\";plain");
        let parsed = rows(&line, ';');
        let restored: Vec<_> = parsed[0].iter().map(|c| refuse(c)).collect();
        assert_eq!(restored, ["=1+1", "a;b", "say \"hi\"", "plain"]);
        assert_eq!(refuse("'quoted"), "'quoted");
    }
}
