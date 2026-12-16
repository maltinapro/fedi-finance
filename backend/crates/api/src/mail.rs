//! Sending e-mails (E05-11): the fallback for partners without FediFinance sends a download link by SMTP.
//! Plain text only, no attachments, no remote content (no tracking pixel). The server sits behind the [`Mailer`] trait
//! so that tests can record the messages.

use fedifinance_common::config::{MailConfig, SmtpTls};
use lettre::{
    Address, Message, SmtpTransport, Transport,
    message::{Mailbox, header::ContentType},
    transport::smtp::authentication::Credentials,
};

use crate::auth::jwks::BoxFuture;

/// One e-mail to one recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutgoingMail {
    pub to: String,
    /// Display name of the recipient, if known.
    pub to_name: Option<String>,
    pub subject: String,
    pub text: String,
    /// Where replies go (the company's own address), if known.
    pub reply_to: Option<String>,
    /// Display name of the sender (the company).
    pub from_name: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("the e-mail is not valid: {0}")]
    Invalid(String),
    #[error("the mail server did not accept the e-mail: {0}")]
    Send(String),
}

pub trait Mailer: Send + Sync {
    fn send<'a>(&'a self, mail: &'a OutgoingMail) -> BoxFuture<'a, Result<(), MailError>>;
}

/// Delivers through an SMTP server (`FEDIFINANCE_SMTP_*`).
pub struct SmtpMailer {
    transport: SmtpTransport,
    from: Address,
}

impl SmtpMailer {
    pub fn new(config: &MailConfig) -> Result<Self, MailError> {
        let from: Address = config
            .from
            .parse()
            .map_err(|e| MailError::Invalid(format!("sender address: {e}")))?;
        let builder = match config.tls {
            SmtpTls::None => SmtpTransport::builder_dangerous(&config.host),
            SmtpTls::StartTls => SmtpTransport::starttls_relay(&config.host)
                .map_err(|e| MailError::Invalid(e.to_string()))?,
            SmtpTls::Tls => {
                SmtpTransport::relay(&config.host).map_err(|e| MailError::Invalid(e.to_string()))?
            }
        }
        .port(config.port);
        let builder = match &config.credentials {
            Some((user, password)) => {
                builder.credentials(Credentials::new(user.clone(), password.expose().to_owned()))
            }
            None => builder,
        };
        Ok(Self {
            transport: builder.build(),
            from,
        })
    }

    fn message(&self, mail: &OutgoingMail) -> Result<Message, MailError> {
        let invalid =
            |what: &str, e: &dyn std::fmt::Display| MailError::Invalid(format!("{what}: {e}"));
        let to: Address = mail.to.parse().map_err(|e| invalid("recipient", &e))?;
        let mut builder = Message::builder()
            .from(Mailbox::new(mail.from_name.clone(), self.from.clone()))
            .to(Mailbox::new(mail.to_name.clone(), to))
            .subject(mail.subject.clone())
            .header(ContentType::TEXT_PLAIN);
        if let Some(reply_to) = &mail.reply_to {
            let reply_to: Address = reply_to.parse().map_err(|e| invalid("reply-to", &e))?;
            builder = builder.reply_to(Mailbox::new(None, reply_to));
        }
        builder
            .body(mail.text.clone())
            .map_err(|e| invalid("message", &e))
    }
}

impl Mailer for SmtpMailer {
    fn send<'a>(&'a self, mail: &'a OutgoingMail) -> BoxFuture<'a, Result<(), MailError>> {
        Box::pin(async move {
            let message = self.message(mail)?;
            let transport = self.transport.clone();
            tokio::task::spawn_blocking(move || transport.send(&message))
                .await
                .map_err(|e| MailError::Send(e.to_string()))?
                .map(|_| ())
                .map_err(|e| MailError::Send(e.to_string()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(from: &str) -> MailConfig {
        MailConfig {
            host: "localhost".into(),
            port: 1025,
            tls: SmtpTls::None,
            credentials: None,
            from: from.into(),
        }
    }

    #[test]
    fn builds_a_plain_text_message() {
        let mailer = SmtpMailer::new(&config("invoices@f1.com")).unwrap();
        let message = mailer
            .message(&OutgoingMail {
                to: "buyer@example.org".into(),
                to_name: Some("Buyer GmbH".into()),
                subject: "Invoice R-1".into(),
                text: "Hello".into(),
                reply_to: Some("office@f1.com".into()),
                from_name: Some("F1 GmbH".into()),
            })
            .unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();
        assert!(raw.contains("buyer@example.org"), "{raw}");
        assert!(raw.contains("Reply-To: office@f1.com"), "{raw}");
        assert!(raw.contains("text/plain"), "{raw}");
        assert!(!raw.contains("text/html"), "{raw}");
    }

    #[test]
    fn rejects_bad_addresses() {
        assert!(SmtpMailer::new(&config("nonsense")).is_err());
        let mailer = SmtpMailer::new(&config("invoices@f1.com")).unwrap();
        let mail = OutgoingMail {
            to: "not an address".into(),
            to_name: None,
            subject: "s".into(),
            text: "t".into(),
            reply_to: None,
            from_name: None,
        };
        assert!(matches!(mailer.message(&mail), Err(MailError::Invalid(_))));
    }
}
