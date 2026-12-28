use serde_json::error::Category;

/// Why an answer could not be read, without quoting any of it as `serde_json` does.
pub fn why_unreadable(error: &serde_json::Error) -> String {
    let text = error.to_string();
    let missing_field = text
        .strip_prefix("missing field `")
        .and_then(|rest| rest.split_once('`'));
    let reason = match (missing_field, error.classify()) {
        (Some((field, _)), _) => return format!("missing field {field}"),
        (None, Category::Io) => "it could not be received",
        (None, Category::Syntax) => "it is not valid JSON",
        (None, Category::Data) => "a value has another type",
        (None, Category::Eof) => "it is cut short",
    };
    if error.line() == 0 {
        reason.to_owned()
    } else {
        format!("{reason}, line {} column {}", error.line(), error.column())
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Deserialize)]
    struct Sample {
        #[serde(rename = "count")]
        _count: u32,
    }

    fn why(body: &str) -> String {
        why_unreadable(&serde_json::from_str::<Sample>(body).expect_err("unreadable"))
    }

    #[test]
    fn the_reason_never_quotes_the_answer() {
        assert_eq!(
            why(r#"{"count":"private name"}"#),
            "a value has another type, line 1 column 23"
        );
        assert_eq!(why("{}"), "missing field count");
        assert_eq!(why(r#"{"count":"#), "it is cut short, line 1 column 9");
        assert_eq!(why("private name"), "it is not valid JSON, line 1 column 1");
    }
}
