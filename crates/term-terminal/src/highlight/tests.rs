    use super::*;
    use term_theme::ColorRgba;

    /// One cell per char (the test strings are ASCII), all eligible
    /// except where `blocked` columns say otherwise.
    fn row(text: &str, blocked: &[u16]) -> (Vec<TerminalCell>, Vec<bool>) {
        let cells = text
            .chars()
            .enumerate()
            .map(|(index, ch)| TerminalCell {
                column: index as u16,
                text: ch.to_string(),
                fg: ColorRgba::rgb(0xffffff),
                bg: None,
                bold: false,
                width: 1,
                spacer: false,
            })
            .collect::<Vec<_>>();
        let eligible = (0..text.chars().count())
            .map(|index| !blocked.contains(&(index as u16)))
            .collect();
        (cells, eligible)
    }

    fn marks(text: &str, blocked: &[u16]) -> Vec<(String, KeywordKind)> {
        let (cells, eligible) = row(text, blocked);
        keyword_matches(text, &cells, &eligible)
            .iter()
            .map(|hit| {
                let slice: String = text
                    .chars()
                    .skip(usize::from(hit.start_col))
                    .take(usize::from(hit.end_col - hit.start_col))
                    .collect();
                (slice, hit.kind)
            })
            .collect()
    }

    #[test]
    fn recognizes_core_kinds() {
        let found = marks("ERROR warning 12:34:56 success 123", &[]);
        for expected in [
            ("ERROR".to_owned(), KeywordKind::Error),
            ("warning".to_owned(), KeywordKind::Warning),
            ("12:34:56".to_owned(), KeywordKind::Time),
            ("success".to_owned(), KeywordKind::Success),
            ("123".to_owned(), KeywordKind::Number),
        ] {
            assert!(found.contains(&expected), "missing {expected:?} in {found:?}");
        }
    }

    #[test]
    fn explicitly_colored_cells_are_never_recolored() {
        // Block the second ERROR (cols 6..11), as explicit SGR would.
        let found = marks("ERROR ERROR warning", &[6, 7, 8, 9, 10]);
        let errors: Vec<_> = found
            .iter()
            .filter(|(_, kind)| *kind == KeywordKind::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{found:?}");
        assert!(found.contains(&("warning".to_owned(), KeywordKind::Warning)));
    }

    #[test]
    fn urls_and_paths_shield_their_contents() {
        let found = marks("http://example.test/error /tmp/error ERROR", &[]);
        let errors: Vec<_> = found
            .iter()
            .filter(|(_, kind)| *kind == KeywordKind::Error)
            .collect();
        assert_eq!(errors, [("ERROR".to_owned(), KeywordKind::Error)]);
    }

    #[test]
    fn prompts_match_at_row_start() {
        let found = marks("$ ls", &[]);
        assert!(found.contains(&("$".to_owned(), KeywordKind::Prompt)), "{found:?}");
    }

    #[test]
    fn phrases_months_and_addresses_span_tokens() {
        let found = marks("file not found Jan 12 15:30 2001:db8::1 255.255.255.255", &[]);
        for expected in [
            ("not found".to_owned(), KeywordKind::Error),
            ("Jan 12 15:30".to_owned(), KeywordKind::Time),
            ("2001:db8::1".to_owned(), KeywordKind::Address),
            ("255.255.255.255".to_owned(), KeywordKind::Address),
        ] {
            assert!(found.contains(&expected), "missing {expected:?} in {found:?}");
        }
    }

    #[test]
    fn options_permissions_and_numbers() {
        let found = marks("-rwxr-xr-x --help=--two 5k 0x1F", &[]);
        for expected in [
            ("-rwxr-xr-x".to_owned(), KeywordKind::Permission),
            ("--help".to_owned(), KeywordKind::Option),
            ("--two".to_owned(), KeywordKind::Option),
            ("5k".to_owned(), KeywordKind::Number),
            ("0x1F".to_owned(), KeywordKind::Number),
        ] {
            assert!(found.contains(&expected), "missing {expected:?} in {found:?}");
        }
    }
}
