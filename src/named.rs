//! Who a message calls, with ADMIRALTY_NAMED_NO_START on. Without it, every @Name in it does.
//!
//! The Admiral calls: the one ship he names, wherever the @ stands; or, when he names several, those a line or a
//! sentence begins with ("@Yamato builds it, @Yahagi and @Atago stay in port" calls @Yamato only). A ship writing an
//! order for an operation calls only those it begins with. When nobody is called, the flagship gets the message;
//! she also gets it when someone named in it was not called.

/// Words that may stand before the name of the one spoken to.
const LEAD_INS: &[&str] = &["hey", "hi", "hello", "ok", "okay", "so", "well", "now", "then", "please", "and", "also", "but"];

/// Where each of `names` (lower case) stands in `text` (lower case) as a whole @word.
fn mention<'a>(text: &str, names: &'a [String]) -> Option<(&'a String, usize)> {
    let rest = text.strip_prefix('@')?;
    let len = rest.find(|c: char| !c.is_alphanumeric()).unwrap_or(rest.len());
    names.iter().find(|n| **n == rest[..len]).map(|n| (n, len + 1))
}

/// The names a passage begins with: "@a, @b and @c: …".
fn leading<'a>(passage: &str, names: &'a [String], out: &mut Vec<&'a String>) {
    let mut t = passage.trim_start_matches(|c: char| c.is_whitespace() || "-*•>!.()#".contains(c) || c.is_ascii_digit());
    loop {
        if let Some((n, len)) = mention(t, names) {
            if !out.contains(&n) { out.push(n); }
            t = &t[len..];
        } else {
            let word = t.split(|c: char| !c.is_alphanumeric()).next().unwrap_or("");
            if !LEAD_INS.contains(&word) { return; }
            t = &t[word.len()..];
        }
        t = t.trim_start_matches(|c: char| c == ',' || c == '&' || c == '+' || c == ' ');
    }
}

/// The names among `names` that `text` calls.
pub fn called(text: &str, names: &[String], admiral: bool) -> Vec<String> {
    let (text, names) = (text.to_lowercase(), names.iter().map(|n| n.to_lowercase()).collect::<Vec<_>>());
    let mut text = text.trim_start();
    // "/sortie @Yamato …" speaks to @Yamato.
    if text.starts_with('/') { text = text.split_once(char::is_whitespace).map_or("", |x| x.1); }
    let mut out = vec![];
    if !admiral {
        leading(text, &names, &mut out);
        return out.into_iter().cloned().collect();
    }
    let named = all(text, &names);
    if named.len() == 1 { return named; }
    for line in text.lines() {
        let mut from = 0;
        for (i, _) in line.match_indices(['.', '!', '?', ';']) {
            if !line[i + 1..].starts_with(' ') { continue; }
            leading(&line[from..i], &names, &mut out);
            from = i + 1;
        }
        leading(&line[from..], &names, &mut out);
    }
    out.into_iter().cloned().collect()
}

/// Every name written with an @, called or not.
pub fn all(text: &str, names: &[String]) -> Vec<String> {
    let text = text.to_lowercase();
    let names: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
    let mut out: Vec<String> = vec![];
    for (i, _) in text.match_indices('@') {
        if text[..i].ends_with(char::is_alphanumeric) { continue; } // an e-mail address
        if let Some((n, _)) = mention(&text[i..], &names) { if !out.contains(n) { out.push(n.clone()); } }
    }
    out
}

#[cfg(test)]
mod tests {
    fn c(text: &str, admiral: bool) -> Vec<String> {
        super::called(text, &["Yamato", "Yahagi", "Atago", "Musashi"].map(String::from), admiral)
    }

    #[test]
    fn whom_the_admiral_speaks_to_is_called() {
        for t in ["@Yamato build it", "could you look at this, @yamato?", "!@Yamato stop", "ask @Yamato to build it", "/sortie @Yamato build it",
                  "@Yamato builds it, @Yahagi and @Atago stay in port", "hey @Yamato, what did @Atago say?", "Good. @Yamato, go on where @Atago stopped"] {
            assert_eq!(c(t, true), ["yamato"], "{t}");
        }
        assert_eq!(c("@Yamato, @Atago and @Musashi: report", true), ["yamato", "atago", "musashi"]);
        assert_eq!(c("Plan:\n- @Yamato: the harness\n2. @Yahagi: the review of @Atago", true), ["yamato", "yahagi"]);
    }

    #[test]
    fn ships_only_spoken_of_are_not() {
        assert!(c("split this between @Yamato and @Atago", true).is_empty());
        assert!(c("build it", true).is_empty());
        assert!(c("write to me@yamato.example or @yamatos", true).is_empty());
        // A ship's order for an operation: its flagship assigns.
        assert!(c("Build the office. @Yamato takes the scene.\n@Atago the review", false).is_empty());
        assert_eq!(c("@Atago: check op 3", false), ["atago"]);
    }
}
