//! Subject, text and HTML for outbound notifications, in each language. Styles are inline and the layout is a `<table>`
//! because mail clients handle stylesheets, `flex` and `grid` badly. The logo is `cid:{LOGO_CID}`, which
//! `SmtpEmailSender` attaches.

mod de;
mod en;
mod es;
mod fr;
mod it;

use chrono::{Datelike, NaiveDate};
use ferrisgit_domain::language::Language;

pub struct EmailContent {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// Content id the mailer attaches the logo image under.
pub const LOGO_CID: &str = "ferrisgit-logo";

const PRIMARY: &str = "#0d1ed3";
const TEXT_PRIMARY: &str = "#1f2937";
const TEXT_SECONDARY: &str = "#6b7280";

/// Every sentence of the mails in one language. `{username}`, `{date}` and `{method}` stand for a value; a mail that
/// doesn't give the value its sentence asks for fails the tests.
struct Texts {
    footer: &'static str,
    hello: &'static str,
    hello_name: &'static str,
    your_username: &'static str,
    activate: &'static str,
    activate_preheader: &'static str,
    first_link_note: &'static str,
    reminder_note: &'static str,
    not_you: &'static str,
    unexpected_mail: &'static str,
    unexpected_change: &'static str,
    account_subject: &'static str,
    account_created: &'static str,
    invitation: &'static str,
    reminder_subject: &'static str,
    activation_reminder: &'static str,
    invitation_reminder: &'static str,
    registration_subject: &'static str,
    registration_requested: &'static str,
    registration_confirm: &'static str,
    registration_button: &'static str,
    registration_ignore: &'static str,
    password_changed_subject: &'static str,
    password_changed_preheader: &'static str,
    password_changed: &'static str,
    change_was_you: &'static str,
    change_was_not_you: &'static str,
    mfa_enrolled_subject: &'static str,
    mfa_enrolled_preheader: &'static str,
    mfa_enrolled: &'static str,
    method_totp: &'static str,
    method_passkey: &'static str,
    addition_was_you: &'static str,
    addition_was_not_you: &'static str,
    mfa_reset_subject: &'static str,
    mfa_reset_preheader: &'static str,
    mfa_reset: &'static str,
    password_reset_subject: &'static str,
    password_reset_preheader: &'static str,
    password_reset: &'static str,
    password_reset_choose: &'static str,
    password_reset_button: &'static str,
    password_reset_note: &'static str,
    access_added_subject: &'static str,
    access_added_preheader: &'static str,
    access_added: &'static str,
    access_git_token: &'static str,
    access_api_token: &'static str,
    access_runner: &'static str,
    email_changed_subject: &'static str,
    email_changed_preheader: &'static str,
    email_changed: &'static str,
    sign_in_alert_subject: &'static str,
    sign_in_alert_preheader: &'static str,
    sign_in_alert: &'static str,
    sign_in_alert_advice: &'static str,
    test_subject: &'static str,
    test_preheader: &'static str,
    test: &'static str,
    /// With `{day}`, `{month}` and `{year}`: a month in letters can't be mistaken for a day, as in 08/10.
    date: &'static str,
    months: [&'static str; 12],
}

fn texts(language: Language) -> &'static Texts {
    match language {
        Language::French => &fr::TEXTS,
        Language::English => &en::TEXTS,
        Language::Spanish => &es::TEXTS,
        Language::Italian => &it::TEXTS,
        Language::German => &de::TEXTS,
    }
}

/// The second factor a mail is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MfaMethod {
    Totp,
    Passkey,
}

/// What was created that opens the account for good, without its password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastingAccess {
    GitToken,
    ApiToken,
    Runner,
}

/// Escapes text for an HTML body or a quoted attribute. Usernames and URLs are user-influenced.
fn esc(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn shell(language: Language, preheader: &str, body_html: &str) -> String {
    let lang = language.code();
    let footer = esc(texts(language).footer);
    let preheader = esc(preheader);
    format!(
        r#"<!doctype html>
<html lang="{lang}">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>FerrisGit</title>
  </head>
  <body style="margin:0; padding:0; background-color:#f4f5f7; font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;">
    <span style="display:none; font-size:1px; color:#f4f5f7; line-height:1px; max-height:0; max-width:0; opacity:0; overflow:hidden;">{preheader}</span>
    <table role="presentation" width="100%" cellpadding="0" cellspacing="0" style="background-color:#f4f5f7; padding:32px 16px;">
      <tr>
        <td align="center">
          <table role="presentation" width="100%" style="max-width:480px; background-color:#ffffff; border-radius:12px; overflow:hidden; box-shadow:0 1px 3px rgba(0,0,0,0.1);" cellpadding="0" cellspacing="0">
            <tr>
              <td style="padding:32px 32px 24px; text-align:center; border-bottom:1px solid #e5e7eb;">
                <img src="cid:{LOGO_CID}" alt="FerrisGit" width="220" style="display:block; width:220px; max-width:100%; height:auto; margin:0 auto;" />
              </td>
            </tr>
            <tr>
              <td style="padding:32px; font-size:14px; line-height:1.6; color:{TEXT_PRIMARY};">
                {body_html}
              </td>
            </tr>
            <tr>
              <td style="padding:20px 32px; background-color:#f9fafb; text-align:center;">
                <p style="margin:0; font-size:12px; color:{TEXT_SECONDARY};">{footer}</p>
              </td>
            </tr>
          </table>
        </td>
      </tr>
    </table>
  </body>
</html>"#
    )
}

fn button(href: &str, label: &str) -> String {
    let href = esc(href);
    let label = esc(label);
    format!(
        r#"<table role="presentation" cellpadding="0" cellspacing="0" style="margin:24px 0;"><tr><td style="border-radius:8px; background-color:{PRIMARY};"><a href="{href}" style="display:inline-block; padding:12px 24px; font-size:14px; font-weight:600; color:#ffffff; text-decoration:none;">{label}</a></td></tr></table>"#
    )
}

/// Splits `template` around its `{name}` placeholders and joins it back, `text` writing what lies between them and
/// `value` the values. In one pass, so that a username such as `{date}` stays what it is.
fn fill(
    template: &str,
    values: &[(&str, &str)],
    text: impl Fn(&str) -> String,
    value: impl Fn(&str) -> String,
) -> String {
    let mut filled = String::new();
    let mut rest = template;
    while let Some((before, (name, after))) = rest
        .split_once('{')
        .and_then(|(before, tail)| Some((before, tail.split_once('}')?)))
    {
        filled.push_str(&text(before));
        match values.iter().find(|(known, _)| *known == name) {
            Some((_, given)) => filled.push_str(&value(given)),
            None => filled.push_str(&text(&format!("{{{name}}}"))),
        }
        rest = after;
    }
    filled.push_str(&text(rest));
    filled
}

/// One block of a mail. The plain-text and the HTML bodies are both written from the same blocks.
enum Block<'a> {
    Paragraph(&'static str),
    Link {
        label: &'static str,
        url: &'a str,
    },
    /// The small print under a link.
    Note(Vec<&'static str>),
    /// The amber box closing the security notifications.
    Warning(&'static str),
}

fn compose(
    language: Language,
    subject: &str,
    preheader: &str,
    values: &[(&str, &str)],
    blocks: &[Block],
) -> EmailContent {
    let plain = |template: &str| fill(template, values, str::to_string, str::to_string);
    let rich = |template: &str| {
        fill(template, values, esc, |value| {
            format!("<strong>{}</strong>", esc(value))
        })
    };
    let text: Vec<String> = blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(template) | Block::Warning(template) => plain(template),
            Block::Link { label, url } => format!("{label}\n{url}"),
            Block::Note(templates) => plain(&templates.join(" ")),
        })
        .collect();
    let html: Vec<String> = blocks
        .iter()
        .map(|block| match block {
            Block::Paragraph(template) => {
                format!(r#"<p style="margin:0 0 16px;">{}</p>"#, rich(template))
            }
            Block::Link { label, url } => button(url, label),
            Block::Note(templates) => format!(
                r#"<p style="margin:16px 0; font-size:13px; color:{TEXT_SECONDARY};">{}</p>"#,
                rich(&templates.join(" "))
            ),
            Block::Warning(template) => format!(
                r#"<p style="margin:0; padding:12px 16px; background-color:#fef3c7; border-radius:8px; color:#92400e;">{}</p>"#,
                rich(template)
            ),
        })
        .collect();
    EmailContent {
        subject: subject.to_string(),
        text: text.join("\n\n"),
        html: shell(language, preheader, &html.join("\n")),
    }
}

fn long_date(language: Language, date: NaiveDate) -> String {
    let t = texts(language);
    // Only French writes the first day of a month as an ordinal in such a date.
    let day = match (language, date.day()) {
        (Language::French, 1) => "1er".to_string(),
        (_, day) => day.to_string(),
    };
    let year = date.year().to_string();
    let values = [
        ("day", day.as_str()),
        ("month", t.months[date.month0() as usize]),
        ("year", year.as_str()),
    ];
    fill(t.date, &values, str::to_string, str::to_string)
}

pub fn account_created(language: Language, username: &str, activation_url: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.account_subject,
        t.activate_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.your_username),
            Block::Paragraph(t.account_created),
            Block::Link {
                label: t.activate,
                url: activation_url,
            },
            Block::Note(vec![t.first_link_note]),
        ],
    )
}

/// Sent when an admin invites someone by e-mail: the invitee chooses their username and password on the linked page.
pub fn invitation(language: Language, activation_url: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.account_subject,
        t.activate_preheader,
        &[],
        &[
            Block::Paragraph(t.hello),
            Block::Paragraph(t.invitation),
            Block::Link {
                label: t.activate,
                url: activation_url,
            },
            Block::Note(vec![t.first_link_note]),
        ],
    )
}

/// `activation_reminder` for an invitation whose name is still to be chosen.
pub fn invitation_reminder(
    language: Language,
    activation_url: &str,
    deletion: NaiveDate,
) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.reminder_subject,
        t.activate_preheader,
        &[("date", &long_date(language, deletion))],
        &[
            Block::Paragraph(t.hello),
            Block::Paragraph(t.invitation_reminder),
            Block::Link {
                label: t.activate,
                url: activation_url,
            },
            Block::Note(vec![t.reminder_note, t.unexpected_mail]),
        ],
    )
}

/// Sent when someone registers themselves: the link proves they own the address and lets them pick a password.
pub fn registration_confirmation(
    language: Language,
    username: &str,
    activation_url: &str,
) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.registration_subject,
        t.registration_subject,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.registration_requested),
            Block::Paragraph(t.your_username),
            Block::Paragraph(t.registration_confirm),
            Block::Link {
                label: t.registration_button,
                url: activation_url,
            },
            Block::Note(vec![t.first_link_note, t.registration_ignore]),
        ],
    )
}

/// Sent while an account is still not activated, each time the previous link has expired. `deletion` is when the
/// account goes away if nobody activates it.
pub fn activation_reminder(
    language: Language,
    username: &str,
    activation_url: &str,
    deletion: NaiveDate,
) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.reminder_subject,
        t.activate_preheader,
        &[
            ("username", username),
            ("date", &long_date(language, deletion)),
        ],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.activation_reminder),
            Block::Link {
                label: t.activate,
                url: activation_url,
            },
            Block::Note(vec![t.reminder_note, t.not_you]),
        ],
    )
}

pub fn password_changed(language: Language, username: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.password_changed_subject,
        t.password_changed_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.password_changed),
            Block::Paragraph(t.change_was_you),
            Block::Warning(t.change_was_not_you),
        ],
    )
}

pub fn mfa_enrolled(language: Language, username: &str, method: MfaMethod) -> EmailContent {
    let t = texts(language);
    let method = match method {
        MfaMethod::Totp => t.method_totp,
        MfaMethod::Passkey => t.method_passkey,
    };
    compose(
        language,
        t.mfa_enrolled_subject,
        t.mfa_enrolled_preheader,
        &[("username", username), ("method", method)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.mfa_enrolled),
            Block::Paragraph(t.addition_was_you),
            Block::Warning(t.addition_was_not_you),
        ],
    )
}

pub fn access_added(
    language: Language,
    username: &str,
    access: LastingAccess,
    name: &str,
) -> EmailContent {
    let t = texts(language);
    let access = match access {
        LastingAccess::GitToken => t.access_git_token,
        LastingAccess::ApiToken => t.access_api_token,
        LastingAccess::Runner => t.access_runner,
    };
    compose(
        language,
        t.access_added_subject,
        t.access_added_preheader,
        &[("username", username), ("access", access), ("name", name)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.access_added),
            Block::Paragraph(t.addition_was_you),
            Block::Warning(t.addition_was_not_you),
        ],
    )
}

/// Sent to the address the account had until then.
pub fn email_changed(language: Language, username: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.email_changed_subject,
        t.email_changed_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.email_changed),
            Block::Paragraph(t.change_was_you),
            Block::Warning(t.change_was_not_you),
        ],
    )
}

/// Sent when the attempts at the second factor run out: whoever made them knows the password.
pub fn sign_in_alert(language: Language, username: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.sign_in_alert_subject,
        t.sign_in_alert_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.sign_in_alert),
            Block::Warning(t.sign_in_alert_advice),
        ],
    )
}

pub fn mfa_reset(language: Language, username: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.mfa_reset_subject,
        t.mfa_reset_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.mfa_reset),
            Block::Warning(t.unexpected_change),
        ],
    )
}

/// Sent when an admin resets someone's password: the old one no longer works, sessions are closed, and the link (valid
/// 1 hour) lets them pick a new one. Has the same warning box as the other security mails, since the user didn't ask.
pub fn password_reset(language: Language, username: &str, reset_url: &str) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.password_reset_subject,
        t.password_reset_preheader,
        &[("username", username)],
        &[
            Block::Paragraph(t.hello_name),
            Block::Paragraph(t.password_reset),
            Block::Paragraph(t.password_reset_choose),
            Block::Link {
                label: t.password_reset_button,
                url: reset_url,
            },
            Block::Note(vec![t.password_reset_note]),
            Block::Warning(t.unexpected_change),
        ],
    )
}

pub fn smtp_test(language: Language) -> EmailContent {
    let t = texts(language);
    compose(
        language,
        t.test_subject,
        t.test_preheader,
        &[],
        &[Block::Paragraph(t.test)],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const URL: &str = "https://git.example.com/activate#token=abc";

    fn deletion() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 10, 8).unwrap()
    }

    fn every_mail(language: Language, username: &str, url: &str) -> Vec<EmailContent> {
        vec![
            account_created(language, username, url),
            invitation(language, url),
            invitation_reminder(language, url, deletion()),
            registration_confirmation(language, username, url),
            activation_reminder(language, username, url, deletion()),
            password_changed(language, username),
            mfa_enrolled(language, username, MfaMethod::Totp),
            mfa_enrolled(language, username, MfaMethod::Passkey),
            mfa_reset(language, username),
            password_reset(language, username, url),
            access_added(language, username, LastingAccess::GitToken, "ci"),
            access_added(language, username, LastingAccess::ApiToken, "ci"),
            access_added(language, username, LastingAccess::Runner, "ci"),
            email_changed(language, username),
            sign_in_alert(language, username),
            smtp_test(language),
        ]
    }

    #[test]
    fn every_mail_is_complete_in_every_language() {
        for language in Language::ALL {
            for mail in every_mail(language, "florian", URL) {
                let name = format!("{language:?}: {}", mail.subject);
                assert!(
                    mail.html
                        .contains(&format!(r#"<html lang="{}">"#, language.code())),
                    "{name}"
                );
                assert!(mail.html.contains("cid:ferrisgit-logo"), "{name}");
                assert!(mail.html.contains(&esc(texts(language).footer)), "{name}");
                // No placeholder is left without its value.
                assert!(!mail.text.contains('{'), "{name}: {}", mail.text);
                let body = mail.html.split_once("</head>").unwrap().1;
                assert!(!body.contains('{'), "{name}: {body}");
                assert!(!mail.subject.is_empty() && !mail.text.is_empty(), "{name}");
            }
        }
    }

    /// A sentence copied from another language and never translated is the likeliest mistake here.
    #[test]
    fn no_two_languages_share_a_mail() {
        for (index, language) in Language::ALL.into_iter().enumerate() {
            for other in &Language::ALL[index + 1..] {
                for (a, b) in every_mail(language, "florian", URL)
                    .iter()
                    .zip(every_mail(*other, "florian", URL))
                {
                    assert_ne!(a.subject, b.subject, "{language:?} and {other:?}");
                    for paragraph in a.text.split("\n\n") {
                        assert!(
                            !b.text.split("\n\n").any(|p| p == paragraph),
                            "{language:?} and {other:?}: {paragraph}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_link_is_in_both_bodies_alone_on_its_line_in_the_text() {
        for language in Language::ALL {
            for mail in [
                account_created(language, "florian", URL),
                invitation(language, URL),
                invitation_reminder(language, URL, deletion()),
                registration_confirmation(language, "florian", URL),
                activation_reminder(language, "florian", URL, deletion()),
                password_reset(language, "florian", URL),
            ] {
                assert!(mail.text.lines().any(|line| line == URL), "{}", mail.text);
                assert!(mail.html.contains(&format!(r#"href="{URL}""#)));
            }
        }
    }

    #[test]
    fn the_text_and_the_html_say_the_same_thing() {
        let mail = registration_confirmation(Language::English, "bob", URL);

        assert_eq!(mail.subject, "Confirm your FerrisGit registration");
        assert_eq!(
            mail.text,
            "Hello bob,\n\n\
             Someone requested a FerrisGit account with this address.\n\n\
             Your username: bob\n\n\
             To confirm your address and choose your password, follow the link below.\n\n\
             Confirm my registration\n\
             https://git.example.com/activate#token=abc\n\n\
             This link expires in 24 hours. After that, we will send you a reminder with a new link every day, and the \
             account will be deleted after 7 days if it has not been activated. If you did not make this request, \
             ignore this message: no account will be usable."
        );
        assert!(
            mail.html.contains("Hello <strong>bob</strong>,"),
            "{}",
            mail.html
        );
        assert!(mail.html.contains("ignore this message"));
    }

    #[test]
    fn a_reminder_says_when_the_account_goes_away() {
        for (language, date) in [
            (Language::French, "le 8 octobre 2026"),
            (Language::English, "on October 8, 2026"),
            (Language::Spanish, "el 8 de octubre de 2026"),
            (Language::Italian, "in data 8 ottobre 2026"),
            (Language::German, "am 8. Oktober 2026"),
        ] {
            for mail in [
                invitation_reminder(language, URL, deletion()),
                activation_reminder(language, "bob", URL, deletion()),
            ] {
                assert!(mail.text.contains(date), "{}", mail.text);
            }
        }
        let first = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert_eq!(long_date(Language::French, first), "1er janvier 2027");
        assert_eq!(long_date(Language::German, first), "1. Januar 2027");
    }

    #[test]
    fn what_a_user_influences_is_escaped_in_the_html_only() {
        let url = "https://x/a?b=1&c=\"2\"";
        for mail in every_mail(Language::French, "<b>x</b>", url) {
            assert!(!mail.html.contains("<b>x</b>"), "{}", mail.html);
            assert!(!mail.html.contains(url), "{}", mail.html);
        }
        let mail = account_created(Language::French, "<b>x</b>", url);
        assert!(mail.html.contains("&lt;b&gt;x&lt;/b&gt;"));
        assert!(mail.html.contains("b=1&amp;c=&quot;2&quot;"));
        assert!(mail.text.contains("<b>x</b>") && mail.text.contains(url));
    }

    #[test]
    fn a_username_that_looks_like_a_placeholder_is_left_as_it_is() {
        let mail = activation_reminder(Language::French, "{date}", URL, deletion());

        assert!(mail.text.starts_with("Bonjour {date},"), "{}", mail.text);
    }

    #[test]
    fn the_security_mails_carry_the_warning_box() {
        for mail in [
            password_changed(Language::French, "f"),
            mfa_enrolled(Language::French, "f", MfaMethod::Passkey),
            mfa_reset(Language::French, "f"),
            password_reset(Language::French, "f", URL),
            access_added(Language::French, "f", LastingAccess::GitToken, "ci"),
            email_changed(Language::French, "f"),
            sign_in_alert(Language::French, "f"),
        ] {
            assert!(mail.html.contains("#fef3c7"), "{}", mail.subject);
        }
    }

    #[test]
    fn a_new_second_factor_is_named() {
        let totp = mfa_enrolled(Language::French, "f", MfaMethod::Totp);
        let passkey = mfa_enrolled(Language::French, "f", MfaMethod::Passkey);

        assert!(
            totp.text
                .contains("une application d'authentification (TOTP)")
        );
        assert!(passkey.text.contains("une clé d'accès (passkey)"));
    }
}
