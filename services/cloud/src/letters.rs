//! What the service writes to people: the sign-in code, and a word when a
//! subscription puts an account on Pro or it goes back to free.
//!
//! **Grove, on paper**: the light side of hura's palette (cream paper, deep
//! green ink, the serif titles) in inline styles and tables, which is what
//! every mail client draws alike. Each letter goes as HTML and as plain text
//! saying the same, for a client that shows only text.
//!
//! Receipts are not written here: Stripe and Apple send their own.

/// A letter, ready to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Letter {
    pub subject: String,
    pub text: String,
    pub html: String,
}

const PAGE: &str = "#f3ead7";
const PAPER: &str = "#fbf7ee";
const RULE: &str = "#e6dcc6";
const INK: &str = "#14261c";
const DIM: &str = "#5d6b60";
const FAINT: &str = "#8a8676";
const PRIMARY: &str = "#1d4b36";
const SANS: &str =
    "-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, sans-serif";
const SERIF: &str = "ui-serif, 'New York', 'Iowan Old Style', Charter, Georgia, serif";
const MONO: &str = "ui-monospace, 'SF Mono', Menlo, Consolas, monospace";

/// Under the subscription letters, whose replies go to a person (the
/// mailer's Reply-To).
const REPLY: &str = "Questions, or something not right? Just reply to this email.";

/// How a subscription is paid for, which says where it is managed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Stripe,
    AppStore,
}

/// `{code} is your hura sign-in code`.
pub fn sign_in_code(code: &str) -> Letter {
    let spaced = code.chars().map(String::from).collect::<Vec<_>>().join(" ");
    Letter {
        subject: format!("{code} is your hura sign-in code"),
        text: format!(
            "Your hura sign-in code\n\n\
             {code}\n\n\
             Type it into hura to sign in. It works for ten minutes, and only once.\n\n\
             If you didn't ask to sign in, you can ignore this email: nobody gets in without the code.\n"
        ),
        html: page(
            "It works for ten minutes, once.",
            &[
                h1("Your sign-in code"),
                p("Type this into hura to sign in."),
                format!(
                    r#"<div style="margin:24px 0;padding:20px 12px;background:{INK};border-radius:14px;text-align:center;font-family:{MONO};font-size:34px;line-height:1;letter-spacing:8px;color:{PAGE};font-weight:600;">{spaced}</div>"#
                ),
                small(
                    "It works for ten minutes, and only once. If you didn't ask to sign in, \
                     you can ignore this email: nobody gets in without the code.",
                ),
            ]
            .concat(),
            "Sent because someone asked to sign in to hura with this address.",
        ),
    }
}

/// The account is on Pro now.
pub fn pro_started(via: Via) -> Letter {
    let manage = match via {
        Via::Stripe => {
            "To change your card, see your invoices or cancel, open Account in hura on your \
             computer and choose Manage Subscription."
        }
        Via::AppStore => {
            "It's billed through your Apple Account: to change or cancel it, open Settings on \
             your iPhone, tap your name, then Subscriptions."
        }
    };
    let what = [
        (
            "Read every minute",
            "Instead of once an hour, all day, whether or not hura is open.",
        ),
        (
            "At once on a webhook",
            "When GitHub or Jira says something changed, it's read straight away.",
        ),
        (
            "No limits",
            "As many trackers, and filters on them, as you like.",
        ),
    ];
    Letter {
        subject: "Welcome to hura cloud Pro".into(),
        text: format!(
            "You're on Pro\n\n\
             Thanks for subscribing. Here's what changed, on every device signed in to your account:\n\n\
             {}\n\
             {manage}\n\n\
             {REPLY}\n",
            what.iter()
                .map(|(title, line)| format!("- {title}. {line}\n"))
                .collect::<String>()
        ),
        html: page(
            "Your trackers are read every minute now.",
            &[
                h1("You're on Pro"),
                p(
                    "Thanks for subscribing. Here's what changed, on every device signed in \
                     to your account:",
                ),
                list(&what),
                small(manage),
                small(REPLY),
            ]
            .concat(),
            "Sent because your hura cloud account started a subscription.",
        ),
    }
}

/// The account is back on free.
pub fn pro_ended() -> Letter {
    let what = [
        (
            "Read once an hour",
            "A webhook from GitHub or Jira waits for that read.",
        ),
        (
            "One tracker, three filters",
            "Any you have beyond that are still read; you just can't add more.",
        ),
    ];
    let back =
        "Want Pro back? Subscribe again from Account in hura, on your iPhone or your computer.";
    Letter {
        subject: "Your hura cloud Pro has ended".into(),
        text: format!(
            "Pro has ended\n\n\
             Your subscription ended, so your account is back on the free plan. Nothing is \
             deleted: your trackers, their filters and their tokens are all still there.\n\n\
             {}\n\
             {back}\n\n\
             {REPLY}\n",
            what.iter()
                .map(|(title, line)| format!("- {title}. {line}\n"))
                .collect::<String>()
        ),
        html: page(
            "Your account is back on the free plan.",
            &[
                h1("Pro has ended"),
                p(
                    "Your subscription ended, so your account is back on the free plan. \
                     Nothing is deleted: your trackers, their filters and their tokens are \
                     all still there.",
                ),
                list(&what),
                small(back),
                small(REPLY),
            ]
            .concat(),
            "Sent because your hura cloud subscription ended.",
        ),
    }
}

/// The page every letter is on: the wordmark, a sheet of paper, and why it
/// was sent. `preheader` is the line a mail client shows beside the subject.
fn page(preheader: &str, body: &str, why: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light">
<meta name="supported-color-schemes" content="light">
<title>hura</title>
</head>
<body style="margin:0;padding:0;background:{PAGE};">
<div style="display:none;max-height:0;overflow:hidden;opacity:0;">{preheader}</div>
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:{PAGE};">
<tr><td align="center" style="padding:40px 16px;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:520px;">
<tr><td style="padding:0 6px 18px;font-family:{SERIF};font-size:24px;font-weight:600;letter-spacing:-0.3px;color:{PRIMARY};">hura</td></tr>
<tr><td style="background:{PAPER};border:1px solid {RULE};border-radius:18px;padding:36px 32px;font-family:{SANS};font-size:16px;line-height:1.6;color:{INK};">
{body}
</td></tr>
<tr><td style="padding:20px 6px 0;font-family:{SANS};font-size:12px;line-height:1.5;color:{FAINT};">{why}<br><a href="https://gethura.app" style="color:{FAINT};">gethura.app</a> · <a href="https://gethura.app/privacy.html" style="color:{FAINT};">Privacy</a></td></tr>
</table>
</td></tr>
</table>
</body>
</html>
"#
    )
}

fn h1(text: &str) -> String {
    format!(
        r#"<h1 style="margin:0 0 12px;font-family:{SERIF};font-size:28px;line-height:1.2;font-weight:600;letter-spacing:-0.4px;color:{INK};">{text}</h1>"#
    )
}

fn p(text: &str) -> String {
    format!(r#"<p style="margin:0 0 16px;">{text}</p>"#)
}

fn small(text: &str) -> String {
    format!(r#"<p style="margin:20px 0 0;font-size:14px;line-height:1.55;color:{DIM};">{text}</p>"#)
}

/// Points, each a title in the primary green and a line after it, between
/// rules.
fn list(points: &[(&str, &str)]) -> String {
    let rows: String = points
        .iter()
        .map(|(title, line)| {
            format!(
                r#"<tr><td style="padding:14px 0;border-top:1px solid {RULE};"><div style="font-weight:600;color:{PRIMARY};">{title}</div><div style="color:{DIM};font-size:15px;line-height:1.5;">{line}</div></td></tr>"#
            )
        })
        .collect();
    format!(
        r#"<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="margin:8px 0 4px;border-bottom:1px solid {RULE};">{rows}</table>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_leads_the_subject_and_is_in_both_bodies() {
        let letter = sign_in_code("482913");
        assert!(letter.subject.starts_with("482913 "));
        assert!(letter.text.contains("482913"));
        assert!(letter.html.contains("4 8 2 9 1 3"));
    }

    #[test]
    fn welcome_says_where_to_manage_it() {
        assert!(
            pro_started(Via::AppStore)
                .text
                .contains("Settings on your iPhone")
        );
        assert!(
            pro_started(Via::Stripe)
                .text
                .contains("Manage Subscription")
        );
        assert!(!pro_started(Via::Stripe).html.contains("Apple"));
    }

    #[test]
    fn subscription_letters_ask_for_a_reply_and_the_code_does_not() {
        assert!(pro_started(Via::Stripe).text.contains(REPLY));
        assert!(pro_ended().html.contains(REPLY));
        assert!(!sign_in_code("482913").text.contains(REPLY));
    }
}
