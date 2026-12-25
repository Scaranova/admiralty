//! A supervisor's answer to permission requests written as text, with ADMIRALTY_ONE_CALL_VERDICT on: one call of the
//! model's instead of two (the tool, then her closing words). It decides what runs on the machine, so it is strict:
//! her whole message must be verdict lines, one per request. Anything else decides nothing.

#[derive(Debug, PartialEq)]
pub struct Verdict { pub id: i64, pub refusal: Option<String> }

/// `GRANT <id>` or `REFUSE <id>: reason`, one a line and nothing else; empty when the text is anything else, or when
/// it answers a request twice.
pub fn parse(text: &str) -> Vec<Verdict> {
    let mut out: Vec<Verdict> = vec![];
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let Some(v) = line(l) else { return vec![] };
        if out.iter().any(|o| o.id == v.id) { return vec![]; }
        out.push(v);
    }
    out
}

fn line(l: &str) -> Option<Verdict> {
    let number = |t: &str| (!t.is_empty() && t.len() < 19 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok()).flatten();
    if let Some(id) = l.strip_prefix("GRANT ") { return Some(Verdict { id: number(id)?, refusal: None }); }
    let (id, why) = l.strip_prefix("REFUSE ")?.split_once(": ")?;
    let why = why.trim();
    (!why.is_empty()).then_some(Verdict { id: number(id)?, refusal: Some(why.into()) })
}

/// A request in front of a supervisor; `again` when it is there for the second time.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked { pub id: i64, pub again: bool }

pub const AGAIN: &str = "Still waiting for your verdict: ";

const AGAIN_FORM: &str = "Your whole message must be one line for each, `GRANT <number>` or `REFUSE <number>: reason`; or call answer_permission.";

/// How a request wants its answer.
pub fn form(id: i64) -> String {
    format!("Unless you must check something first, your whole message is one line per request, nothing before or after it, and no \
tool call:\nGRANT {id}\nor\nREFUSE {id}: the reason, for her to read\nAny other wording decides nothing. (answer_permission remains \
for `always`, which grants her this tool for the rest of the operation, save what is risky, or to add a note to a grant.)")
}

/// A request or a reminder that arrives together with other messages: those want words of hers, which would void the
/// lines, so it asks for the tool instead.
pub fn by_tool(message: &str) -> String {
    requests(message).iter().fold(message.replace(AGAIN_FORM, "Call answer_permission for each."), |m, a|
        m.replace(&form(a.id), &format!("Call answer_permission with id {} and allow true or false, with the reason of a refusal.", a.id)))
}

/// Asks once more for those her turn left unanswered. `texts`: the requests themselves, when a compaction may have
/// taken them from her.
pub fn reminder(ids: &[i64], texts: &[String]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    let texts: String = texts.iter().map(|t| format!("\n\n{t}")).collect();
    format!("[Admiralty] {AGAIN}{}. {AGAIN_FORM} Without it the Admiral is asked.{texts}", ids.join(", "))
}

/// The requests in a message to a supervisor, however many were gathered in it.
pub fn requests(text: &str) -> Vec<Asked> {
    let old: Vec<i64> = text.split(AGAIN).skip(1).flat_map(|t| t.split('.').next().unwrap_or("").split(", ").filter_map(|n| n.parse().ok())).collect();
    // A reminder may repeat its requests: they are not new for that.
    let new = text.split(crate::fleet::PERMISSION_HEAD).skip(1)
        .filter_map(|t| { let (id, rest) = t.split_once(' ')?; rest.starts_with("from @").then(|| id.parse().ok())? })
        .filter(|id| !old.contains(id)).map(|id| Asked { id, again: false });
    new.chain(old.iter().map(|id| Asked { id: *id, again: true })).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_verdict_lines_decide() {
        let g = |id| Verdict { id, refusal: None };
        assert_eq!(parse("GRANT 12"), [g(12)]);
        assert_eq!(parse("GRANT 12\n\nREFUSE 13: outside the work: /etc\n"), [g(12), Verdict { id: 13, refusal: Some("outside the work: /etc".into()) }]);
        for t in ["", "ok", "GRANT", "GRANT ", "GRANT x", "GRANT 12 13", "GRANT 12.", "GRANT -12", "GRANT +12", "grant 12", " GRANT 12", "GRANT  12", "GRANT 12 ",
                  "**GRANT 12**", "`GRANT 12`", "> GRANT 12", "GRANT 12: if you keep out of git", "I would not GRANT 12", "GRANT 12\nbut only once",
                  "Granting.\nGRANT 12", "```\nGRANT 12\n```", "REFUSE 12", "REFUSE 12:", "REFUSE 12: ", "REFUSE 12 no", "GRANT 12\nREFUSE 12: no",
                  "GRANT 12\nGRANT 12", "GRANT 99999999999999999999", "GRANT ١٢", "GRANT 12\u{a0}"] {
            assert_eq!(parse(t), [], "{t:?}");
        }
    }

    #[test]
    fn among_other_messages_the_tool_is_asked_for() {
        let t = by_tool(&format!("[Akagi] Permission request 7 from @Akagi: ls\nInput: x\nYou answer it. {} Grant what she needs.", form(7)));
        assert_eq!(t, "[Akagi] Permission request 7 from @Akagi: ls\nInput: x\nYou answer it. Call answer_permission with id 7 and allow true or false, \
with the reason of a refusal. Grant what she needs.");
        let r = by_tool(&reminder(&[5, 6], &[]));
        assert!(!r.contains("GRANT") && r.contains("5, 6. Call answer_permission for each."), "{r}");
        assert_eq!(by_tool("[Nagato] build"), "[Nagato] build");
    }

    #[test]
    fn requests_are_found_in_a_batch() {
        let t = format!("3 messages…\n1. {}\n2. [Mutsu] Permission request 7 from @Mutsu: ls\n3. [Yahagi] Permission request 8 from @Yahagi: x", reminder(&[5, 6], &[]));
        assert_eq!(requests(&t).iter().map(|a| (a.id, a.again)).collect::<Vec<_>>(), [(7, false), (8, false), (5, true), (6, true)]);
        assert!(requests("Permission request granted. Permission request x from @a").is_empty());
        let whole = reminder(&[5], &["Permission request 5 from @Mutsu: ls\nTool: Bash".into()]);
        assert!(whole.ends_with("\n\nPermission request 5 from @Mutsu: ls\nTool: Bash"));
        assert_eq!(requests(&whole), [Asked { id: 5, again: true }]);
    }
}
