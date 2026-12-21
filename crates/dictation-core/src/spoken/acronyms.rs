//! Letters spelled out one by one are written as the acronym: "the A P I is down" is "the API
//! is down", and "a.p.i." as some models write it is "API" too. Three or more single letters
//! are needed, so a sentence such as "I am a" never changes, and the person's Dictionary still
//! wins afterwards ("A W S" becomes "AWS", which a term can then respell).

/// `transcript` with runs of three or more spelled letters joined into an acronym.
pub(super) fn apply(transcript: &str) -> String {
    let tokens: Vec<&str> = transcript.split(' ').collect();
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let mut end = index;
        let mut letters = String::new();
        let mut trailing = String::new();
        while end < tokens.len() {
            let Some((letter, punctuation)) = spelled_letter(tokens[end]) else {
                break;
            };
            letters.push(letter);
            end += 1;
            // A comma or period after a letter ends the run there.
            if !punctuation.is_empty() {
                trailing = punctuation;
                break;
            }
        }
        if letters.chars().count() >= 3 {
            out.push(format!("{letters}{trailing}"));
            index = end;
        } else {
            out.push(tokens[index].to_string());
            index += 1;
        }
    }
    out.join(" ")
}

/// A token that is one letter (optionally dotted, "a."), uppercased, with punctuation after it
/// that is not the letter's own dot.
fn spelled_letter(token: &str) -> Option<(char, String)> {
    let mut chars = token.chars();
    let letter = chars.next()?;
    if !letter.is_alphabetic() {
        return None;
    }
    let rest: String = chars.collect();
    let punctuation = match rest.as_str() {
        "" | "." => String::new(),
        ".," | "," => ",".to_string(),
        _ => return None,
    };
    let upper = letter.to_uppercase().next()?;
    Some((upper, punctuation))
}

#[cfg(test)]
mod tests {
    use super::apply;

    #[test]
    fn joins_spelled_letters() {
        assert_eq!(apply("the A P I is down"), "the API is down");
        assert_eq!(apply("call the a. w. s. team"), "call the AWS team");
        assert_eq!(apply("use S Q L, then go"), "use SQL, then go");
        assert_eq!(apply("I am a person"), "I am a person");
        assert_eq!(apply("Plan B is ok"), "Plan B is ok");
    }
}
