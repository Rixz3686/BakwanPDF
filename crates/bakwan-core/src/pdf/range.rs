use std::collections::BTreeSet;

fn parse_endpoint(token: &str, max_pages: usize) -> Result<usize, String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err("empty page token".to_string());
    }
    if trimmed.eq_ignore_ascii_case("end") {
        return Ok(max_pages);
    }
    let page = trimmed
        .parse::<usize>()
        .map_err(|_| format!("invalid page number '{trimmed}'"))?;
    if page == 0 {
        return Err("page numbers are 1-based; 0 is invalid".to_string());
    }
    if page > max_pages {
        return Err(format!("page {page} exceeds max pages ({max_pages})"));
    }
    Ok(page)
}

pub fn parse_page_ranges(input: &str, max_pages: usize) -> Result<Vec<usize>, String> {
    if max_pages == 0 {
        return Err("document has 0 pages".to_string());
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    let mut indices = BTreeSet::new();
    for raw_part in trimmed.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err("empty segment in page range".to_string());
        }
        if let Some((start_str, end_str)) = part.split_once('-') {
            if end_str.contains('-') {
                return Err(format!("malformed range '{part}'"));
            }
            let start = parse_endpoint(start_str, max_pages)?;
            let end = parse_endpoint(end_str, max_pages)?;
            if start > end {
                return Err(format!("range start {start} > end {end}"));
            }
            for p in start..=end {
                indices.insert(p - 1);
            }
        } else {
            let page = parse_endpoint(part, max_pages)?;
            indices.insert(page - 1);
        }
    }

    Ok(indices.into_iter().collect())
}

pub fn format_page_ranges(indices: &[usize]) -> String {
    if indices.is_empty() {
        return String::new();
    }
    let sorted: BTreeSet<usize> = indices.iter().copied().collect();
    let mut parts = Vec::new();
    let mut iter = sorted.into_iter();
    let mut run_start = iter.next().expect("non-empty");
    let mut run_end = run_start;

    for idx in iter {
        if idx == run_end.saturating_add(1) {
            run_end = idx;
        } else {
            parts.push(format_run(run_start, run_end));
            run_start = idx;
            run_end = idx;
        }
    }
    parts.push(format_run(run_start, run_end));
    parts.join(", ")
}

fn format_run(start_zero: usize, end_zero: usize) -> String {
    let start = start_zero.saturating_add(1);
    let end = end_zero.saturating_add(1);
    if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_ranges_and_end() {
        assert_eq!(parse_page_ranges("1, 3-5, 10", 12).unwrap(), vec![0, 2, 3, 4, 9]);
        assert_eq!(parse_page_ranges("8-end", 10).unwrap(), vec![7, 8, 9]);
        assert_eq!(parse_page_ranges(" 2 - END , 1 ", 4).unwrap(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn deduplicates_and_sorts() {
        assert_eq!(parse_page_ranges("5, 2-4, 3, 1", 6).unwrap(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn rejects_invalid_inputs() {
        assert!(parse_page_ranges("1", 0).is_err());
        assert!(parse_page_ranges("0", 5).is_err());
        assert!(parse_page_ranges("1, 6", 5).is_err());
        assert!(parse_page_ranges("5-3", 10).is_err());
        assert!(parse_page_ranges("1-2-3", 10).is_err());
        assert!(parse_page_ranges("abc", 10).is_err());
        assert!(parse_page_ranges("1, ", 10).is_err());
        assert!(parse_page_ranges("-3", 10).is_err());
    }

    #[test]
    fn format_round_trip() {
        let orig = vec![0, 2, 3, 4, 7, 8, 9];
        let formatted = format_page_ranges(&orig);
        assert_eq!(formatted, "1, 3-5, 8-10");
        assert_eq!(parse_page_ranges(&formatted, 10).unwrap(), orig);
        assert_eq!(format_page_ranges(&[]), "");
    }
}
