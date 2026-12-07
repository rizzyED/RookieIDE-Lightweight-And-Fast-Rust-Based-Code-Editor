use std::collections::HashSet;

use gtk::prelude::*;

pub fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub fn get_word_prefix_at_cursor(
    buffer: &gtk::TextBuffer,
) -> (gtk::TextIter, gtk::TextIter, String) {
    let cursor_iter = buffer.iter_at_mark(&buffer.get_insert());
    let mut word_start = cursor_iter;

    while word_start.backward_char() {
        let mut check = word_start;
        check.forward_char();
        let s = buffer.text(&word_start, &check, false);
        let mut chars = s.chars();
        let ok = match (chars.next(), chars.next()) {
            (Some(c), None) => is_ident_char(c),
            _ => false,
        };
        if !ok {
            word_start.forward_char();
            break;
        }
    }

    let prefix = buffer.text(&word_start, &cursor_iter, false).to_string();
    (word_start, cursor_iter, prefix)
}

pub fn get_line_leading_indent(buffer: &gtk::TextBuffer, word_start: &gtk::TextIter) -> String {
    let line_start = buffer
        .iter_at_line(word_start.line())
        .unwrap_or(*word_start);
    let prefix_before_word = buffer.text(&line_start, word_start, false);
    prefix_before_word
        .chars()
        .take_while(|&c| c == ' ' || c == '\t')
        .collect()
}

pub fn get_matching_tokens(prefix: &str, ext: &str) -> Vec<&'static str> {
    let lower_prefix = prefix.to_lowercase();
    let mut tokens: Vec<&'static str> = vec![
        "printf", "private", "public", "protected", "package", "pass",
        "println!", "print", "parse", "pointer", "param", "return",
        "if", "else", "for", "while", "switch", "case", "break", "continue",
        "void", "int", "float", "double", "char", "bool", "string",
        "class", "struct", "enum", "interface", "static", "const", "var",
        "function", "def", "fn", "main", "import", "include", "true", "false", "null",
    ];

    match ext {
        "c" => tokens.extend_from_slice(&[
            "printf", "scanf", "malloc", "free", "sizeof", "typedef", "NULL",
        ]),
        "java" => tokens.extend_from_slice(&[
            "System.out.println",
            "public static void main",
            "String",
            "override",
            "new",
        ]),
        "py" => tokens.extend_from_slice(&[
            "print", "pass", "elif", "lambda", "self", "None", "True", "False",
        ]),
        "js" => tokens.extend_from_slice(&[
            "console.log", "async", "await", "let", "const", "export", "import",
        ]),
        "rs" => tokens.extend_from_slice(&[
            "println!", "eprintln!", "match", "impl", "trait", "pub", "let", "mut",
            "Some", "None", "Ok", "Err", "Vec", "String",
        ]),
        _ => {}
    }

    let mut seen: HashSet<&'static str> = HashSet::new();
    let mut matches: Vec<&'static str> = Vec::new();
    for tok in tokens {
        if tok.to_lowercase().starts_with(&lower_prefix) && seen.insert(tok) {
            matches.push(tok);
        }
    }
    matches
}

pub fn get_completed_token_text(token: &str, ext: &str, base_indent: &str) -> String {
    if ext == "py" {
        return match token {
            "while" | "if" => format!("{token} :\n{base_indent}    "),
            "for" => format!("for  in :\n{base_indent}    "),
            "def" => format!("def ():\n{base_indent}    "),
            "print" => "print()".to_string(),
            _ => token.to_string(),
        };
    }

    match token {
        "while" | "if" | "switch" | "for" => {
            format!("{token} () {{\n{base_indent}    \n{base_indent}}}")
        }
        "function" => format!("function () {{\n{base_indent}    \n{base_indent}}}"),
        "printf"
        | "println!"
        | "eprintln!"
        | "print"
        | "scanf"
        | "console.log"
        | "System.out.println" => format!("{token}()"),
        _ => token.to_string(),
    }
}

pub fn get_token_cursor_char_offset(completed_text: &str) -> i32 {
    if let Some(open_paren) = completed_text.find('(') {
        completed_text[..open_paren].chars().count() as i32 + 1
    } else {
        completed_text.chars().count() as i32
    }
}

pub fn get_closing_pair(ch: &str) -> Option<&'static str> {
    match ch {
        "(" => Some(")"),
        "[" => Some("]"),
        "{" => Some("}"),
        "\"" => Some("\""),
        "'" => Some("'"),
        "`" => Some("`"),
        _ => None,
    }
}

pub fn is_closing_char(ch: &str) -> bool {
    matches!(ch, ")" | "]" | "}" | "\"" | "'" | "`")
}

pub fn try_remove_empty_pair(buffer: &gtk::TextBuffer) -> bool {
    let iter = buffer.iter_at_mark(&buffer.get_insert());
    let mut prev_iter = iter;
    let mut next_iter = iter;
    if !prev_iter.backward_char() || !next_iter.forward_char() {
        return false;
    }

    let left = buffer.text(&prev_iter, &iter, false);
    let right = buffer.text(&iter, &next_iter, false);
    if get_closing_pair(left.as_str()) == Some(right.as_str()) {
        buffer.begin_user_action();
        buffer.delete(&mut prev_iter, &mut next_iter);
        buffer.end_user_action();
        return true;
    }
    false
}

pub fn try_expand_pair_newline(buffer: &gtk::TextBuffer) -> bool {
    let mut iter = buffer.iter_at_mark(&buffer.get_insert());
    let mut prev_iter = iter;
    let mut next_iter = iter;
    if !prev_iter.backward_char() || !next_iter.forward_char() {
        return false;
    }

    let left = buffer.text(&prev_iter, &iter, false);
    let right = buffer.text(&iter, &next_iter, false);
    if (left == "{" && right == "}") || (left == "(" && right == ")") {
        let line_start = buffer.iter_at_line(iter.line()).unwrap_or(iter);
        let line_prefix = buffer.text(&line_start, &iter, false);
        let base_indent: String = line_prefix
            .chars()
            .take_while(|&c| c == ' ' || c == '\t')
            .collect();
        let inner_indent = format!("{base_indent}    ");
        let insert_block = format!("\n{inner_indent}\n{base_indent}");
        let start_off = iter.offset();
        let inner_chars = 1 + inner_indent.chars().count() as i32;

        buffer.begin_user_action();
        buffer.insert(&mut iter, &insert_block);
        let target_iter = buffer.iter_at_offset(start_off + inner_chars);
        buffer.place_cursor(&target_iter);
        buffer.end_user_action();
        return true;
    }
    false
}

pub fn lookup_snippet(ext: &str, trigger: &str) -> Option<&'static str> {
    match trigger {
        "if" => Some(if ext == "py" {
            "if $0:\n    pass"
        } else {
            "if ($0) {\n    \n}"
        }),
        "for" => Some(match ext {
            "py" => "for i in range($0):\n    pass",
            "rs" => "for i in 0..$0 {\n    \n}",
            _ => "for (int i = 0; i < $0; i++) {\n    \n}",
        }),
        "while" => Some(if ext == "py" {
            "while $0:\n    pass"
        } else {
            "while ($0) {\n    \n}"
        }),
        _ => match ext {
            "c" => match trigger {
                "main" => Some("int main(void) {\n    $0\n    return 0;\n}"),
                "inc" => Some("#include <$0.h>"),
                "pf" => Some("printf(\"$0\\n\");"),
                _ => None,
            },
            "java" => match trigger {
                "psvm" => Some("public static void main(String[] args) {\n    $0\n}"),
                "sout" => Some("System.out.println($0);"),
                _ => None,
            },
            "py" => match trigger {
                "fn" => Some("def $0():\n    pass"),
                "main" => Some("if __name__ == \"__main__\":\n    $0"),
                _ => None,
            },
            "js" => match trigger {
                "fn" => Some("function $0() {\n    \n}"),
                "cl" => Some("console.log($0);"),
                _ => None,
            },
            "rs" => match trigger {
                "main" => Some("fn main() {\n    $0\n}"),
                "pl" => Some("println!(\"$0\");"),
                _ => None,
            },
            "html" | "htm" => match trigger {
                "html5" => Some(
                    "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n    <meta charset=\"UTF-8\">\n    <title>$0</title>\n</head>\n<body>\n    \n</body>\n</html>",
                ),
                _ => None,
            },
            _ => None,
        },
    }
}

pub fn try_expand_snippet(buffer: &gtk::TextBuffer, ext: &str) -> bool {
    let (mut word_start, mut cursor_iter, trigger_raw) = get_word_prefix_at_cursor(buffer);
    let trigger = trigger_raw.trim();
    if trigger.is_empty() {
        return false;
    }

    let Some(snippet) = lookup_snippet(ext, trigger) else {
        return false;
    };

    let base_indent = get_line_leading_indent(buffer, &word_start);
    let expanded = snippet.replace('\n', &format!("\n{base_indent}"));
    let cursor_char_rel = match expanded.find("$0") {
        Some(byte_idx) => expanded[..byte_idx].chars().count() as i32,
        None => expanded.chars().count() as i32,
    };
    let final_text = expanded.replace("$0", "");
    let start_off = word_start.offset();

    buffer.begin_user_action();
    buffer.delete(&mut word_start, &mut cursor_iter);
    let mut ins_iter = buffer.iter_at_offset(start_off);
    buffer.insert(&mut ins_iter, &final_text);
    let target_iter = buffer.iter_at_offset(start_off + cursor_char_rel);
    buffer.place_cursor(&target_iter);
    buffer.end_user_action();
    true
}
