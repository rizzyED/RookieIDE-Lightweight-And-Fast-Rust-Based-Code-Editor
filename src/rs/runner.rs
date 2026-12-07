pub fn sanitize_output_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for c in raw.chars() {
        if (!c.is_control()) || c == '\n' || c == '\t' {
            out.push(c);
        }
    }
    out.trim().to_string()
}

pub fn line_looks_like_error(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("error:")
        || lower.contains("error[")
        || lower.contains("error [")
        || lower.contains("fatal error")
        || lower.contains("exception")
        || lower.contains("cannot find symbol")
        || lower.contains("undefined reference")
        || lower.contains("syntaxerror")
        || lower.contains("failed (exit code")
        || lower.starts_with("error:")
        || lower.starts_with("failed")
}

/// Extracts `(Option<candidate_file>, one_based_line)` pairs from compiler/runtime output.
pub fn extract_error_locations(output: &str) -> Vec<(Option<String>, i32)> {
    let mut results = Vec::new();

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();

        // Rustc style: "--> src/main.rs:12:5"
        if let Some(arrow_rest) = trimmed.strip_prefix("-->") {
            let loc = arrow_rest.trim();
            if let Some((file, line)) = parse_colon_file_line(loc) {
                results.push((Some(file), line));
                continue;
            }
        }

        // Python traceback style: File "main.py", line 12
        if let Some(after_file) = trimmed.strip_prefix("File \"")
            && let Some(quote_end) = after_file.find('"')
        {
            let file = after_file[..quote_end].to_string();
            let rest = &after_file[quote_end + 1..];
            if let Some(after_line_kw) = rest.trim_start().strip_prefix(", line ") {
                let digits: String = after_line_kw
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                if let Ok(line) = digits.parse::<i32>()
                    && line > 0
                {
                    results.push((Some(file), line));
                    continue;
                }
            }
        }

        if !line_looks_like_error(raw_line) {
            continue;
        }

        // Standard GCC / Clang / javac style: "file.c:12:5: error: ..."
        if let Some((file, line)) = parse_colon_file_line(raw_line) {
            results.push((Some(file), line));
        }
    }

    results
}

fn parse_colon_file_line(text: &str) -> Option<(String, i32)> {
    let bytes = text.as_bytes();
    let mut search_from = 0;
    while let Some(rel_first) = text[search_from..].find(':') {
        let first_colon = search_from + rel_first;
        if first_colon > 0 {
            let after_first = first_colon + 1;
            if after_first < bytes.len() {
                let rest = &text[after_first..];
                // Match ":<digits>:" or ":<digits>" at end of token
                let digits_len = rest
                    .bytes()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                if digits_len > 0 {
                    let after_digits = &rest[digits_len..];
                    if after_digits.is_empty()
                        || after_digits.starts_with(':')
                        || after_digits.starts_with(' ')
                    {
                        if let Ok(parsed_line) = rest[..digits_len].parse::<i32>()
                            && parsed_line > 0
                        {
                            let candidate_file = text[..first_colon].trim().to_string();
                            if !candidate_file.is_empty() {
                                return Some((candidate_file, parsed_line));
                            }
                        }
                    }
                }
            }
        }
        search_from = first_colon + 1;
    }
    None
}

#[cfg(feature = "vte")]
pub fn shell_escape(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}
