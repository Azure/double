//! A certificate's management policy: what a caller may set in it, its defaults, and its JSON.

use serde_json::{Map, Value, json};

use super::Refusal;
use super::x509::{KEY_USAGES, Parsed, arcs};

const SERVER_AUTHENTICATION: &str = "1.3.6.1.5.5.7.3.1";
const CLIENT_AUTHENTICATION: &str = "1.3.6.1.5.5.7.3.2";

/// The properties of a JSON object, each taken once, so that what stays is what isn't served. A
/// property that is `null` counts as absent.
#[derive(Clone)]
pub(crate) struct Fields {
    path: String,
    fields: Map<String, Value>,
}

impl Fields {
    pub(crate) fn new(path: &str, value: Value) -> Result<Self, Refusal> {
        match value {
            Value::Object(mut fields) => {
                fields.retain(|_, value| !value.is_null());
                Ok(Self {
                    path: path.to_owned(),
                    fields,
                })
            }
            _ => Err(Refusal::invalid(format!("{path} must be an object."))),
        }
    }

    fn name(&self, field: &str) -> String {
        if self.path == "The request body" {
            field.to_owned()
        } else {
            format!("{}.{field}", self.path)
        }
    }

    fn typed<T>(
        &mut self,
        field: &str,
        kind: &str,
        read: impl FnOnce(Value) -> Option<T>,
    ) -> Result<Option<T>, Refusal> {
        let Some(value) = self.fields.remove(field) else {
            return Ok(None);
        };
        read(value)
            .map(Some)
            .ok_or_else(|| Refusal::invalid(format!("{} must be {kind}.", self.name(field))))
    }

    pub(crate) fn boolean(&mut self, field: &str) -> Result<Option<bool>, Refusal> {
        self.typed(field, "a boolean", |value| value.as_bool())
    }

    pub(crate) fn text(&mut self, field: &str) -> Result<Option<String>, Refusal> {
        self.typed(field, "a string", |value| match value {
            Value::String(text) => Some(text),
            _ => None,
        })
    }

    pub(crate) fn number(&mut self, field: &str) -> Result<Option<u32>, Refusal> {
        self.typed(field, "a whole number that isn't negative", |value| {
            value.as_u64().and_then(|number| u32::try_from(number).ok())
        })
    }

    pub(crate) fn texts(&mut self, field: &str) -> Result<Option<Vec<String>>, Refusal> {
        self.typed(field, "a list of strings", |value| match value {
            Value::Array(items) => items
                .into_iter()
                .map(|item| match item {
                    Value::String(text) => Some(text),
                    _ => None,
                })
                .collect(),
            _ => None,
        })
    }

    pub(crate) fn object(&mut self, field: &str) -> Result<Option<Self>, Refusal> {
        let name = self.name(field);
        self.fields
            .remove(field)
            .map(|value| Self::new(&name, value))
            .transpose()
    }

    fn objects(&mut self, field: &str) -> Result<Option<Vec<Self>>, Refusal> {
        let name = self.name(field);
        match self.fields.remove(field) {
            None => Ok(None),
            Some(Value::Array(items)) => items
                .into_iter()
                .map(|item| Self::new(&name, item))
                .collect::<Result<Vec<_>, _>>()
                .map(Some),
            Some(_) => Err(Refusal::invalid(format!("{name} must be a list."))),
        }
    }

    /// The tags in field `tags`, whose values must be strings.
    pub(crate) fn tags(
        &mut self,
    ) -> Result<Option<std::collections::BTreeMap<String, String>>, Refusal> {
        self.typed("tags", "an object whose values are strings", |value| {
            serde_json::from_value(value).ok()
        })
    }

    /// Drops what the service itself writes, and a client may send back.
    pub(crate) fn ignore(&mut self, fields: &[&str]) {
        for field in fields {
            self.fields.remove(*field);
        }
    }

    /// Refuses what no one took.
    pub(crate) fn finish(self) -> Result<(), Refusal> {
        match self.fields.keys().next() {
            None => Ok(()),
            Some(field) => Err(Refusal::unserved(format!(
                "Azure Double doesn't serve {}.",
                self.name(field)
            ))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyKind {
    /// An RSA key of this many bits.
    Rsa(u32),
    /// A key on the P-256 curve.
    Ec,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ContentType {
    Pkcs12,
    Pem,
}

impl ContentType {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pkcs12 => "application/x-pkcs12",
            Self::Pem => "application/x-pem-file",
        }
    }
}

/// Subject alternative names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sans {
    pub(crate) emails: Vec<String>,
    pub(crate) dns_names: Vec<String>,
    pub(crate) upns: Vec<String>,
    pub(crate) uris: Vec<String>,
    pub(crate) ip_addresses: Vec<String>,
}

#[derive(Clone, Copy, Debug)]
enum Trigger {
    Percentage(u32),
    Days(u32),
}

/// What Azure would do as a certificate nears its end. The vault keeps these and doesn't act on
/// them.
#[derive(Clone, Copy, Debug)]
struct LifetimeAction {
    trigger: Trigger,
    action: &'static str,
}

#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Each one is a property of the published CertificatePolicy."
)]
pub(crate) struct Policy {
    pub(crate) exportable: bool,
    pub(crate) key: KeyKind,
    pub(crate) reuse_key: bool,
    pub(crate) content_type: ContentType,
    pub(crate) subject: String,
    pub(crate) sans: Option<Sans>,
    pub(crate) ekus: Vec<String>,
    pub(crate) key_usage: Vec<&'static str>,
    pub(crate) validity_months: u32,
    pub(crate) ca: bool,
    /// `None` until a caller sets them, because the default depends on the issuer.
    lifetime_actions: Option<Vec<LifetimeAction>>,
    pub(crate) issuer: String,
    certificate_type: Option<String>,
    certificate_transparency: Option<bool>,
    enabled: bool,
    created: i64,
    pub(crate) updated: i64,
}

impl Policy {
    /// The defaults that the recorded `VerifyCertificateCreateDefaultPolicy` exchange shows.
    pub(crate) fn new(now: i64) -> Self {
        Self {
            exportable: true,
            key: KeyKind::Rsa(2048),
            reuse_key: false,
            content_type: ContentType::Pkcs12,
            subject: String::new(),
            sans: None,
            ekus: vec![
                SERVER_AUTHENTICATION.to_owned(),
                CLIENT_AUTHENTICATION.to_owned(),
            ],
            key_usage: vec!["digitalSignature", "keyEncipherment"],
            validity_months: 12,
            ca: false,
            lifetime_actions: None,
            issuer: "Unknown".to_owned(),
            certificate_type: None,
            certificate_transparency: None,
            enabled: true,
            created: now,
            updated: now,
        }
    }

    /// Takes from an imported certificate what it states itself.
    pub(crate) fn describe(&mut self, parsed: Parsed, key: KeyKind, content_type: ContentType) {
        self.key = key;
        self.content_type = content_type;
        self.subject = parsed.subject;
        self.sans = parsed.sans;
        self.ekus = parsed.ekus;
        self.key_usage = parsed.key_usage;
        self.ca = parsed.ca;
        self.validity_months = months(parsed.not_before, parsed.not_after);
    }

    /// Sets what `input` names and keeps the rest.
    pub(crate) fn apply(&mut self, mut input: Fields) -> Result<(), Refusal> {
        input.ignore(&["id"]);
        if let Some(key) = input.object("key_props")? {
            self.apply_key(key)?;
        }
        if let Some(mut secret) = input.object("secret_props")? {
            if let Some(content_type) = secret.text("contentType")? {
                self.content_type = [ContentType::Pkcs12, ContentType::Pem]
                    .into_iter()
                    .find(|known| known.name().eq_ignore_ascii_case(&content_type))
                    .ok_or_else(|| {
                        Refusal::invalid(
                            "policy.secret_props.contentType must be application/x-pkcs12 or application/x-pem-file.",
                        )
                    })?;
            }
            secret.finish()?;
        }
        if let Some(x509) = input.object("x509_props")? {
            self.apply_x509(x509)?;
        }
        if let Some(actions) = input.objects("lifetime_actions")? {
            self.lifetime_actions = Some(
                actions
                    .into_iter()
                    .map(lifetime_action)
                    .collect::<Result<_, _>>()?,
            );
        }
        if let Some(mut issuer) = input.object("issuer")? {
            if let Some(name) = issuer.text("name")? {
                // `Self` and `Unknown` are the service's own names, which it writes this way.
                self.issuer = ["Self", "Unknown"]
                    .into_iter()
                    .find(|known| known.eq_ignore_ascii_case(&name))
                    .map_or(name, str::to_owned);
            }
            self.certificate_type = issuer.text("cty")?.or(self.certificate_type.take());
            self.certificate_transparency = issuer
                .boolean("cert_transparency")?
                .or(self.certificate_transparency);
            issuer.finish()?;
        }
        if let Some(mut attributes) = input.object("attributes")? {
            attributes.ignore(&["created", "updated", "recoveryLevel", "recoverableDays"]);
            self.enabled = attributes.boolean("enabled")?.unwrap_or(self.enabled);
            attributes.finish()?;
        }
        input.finish()
    }

    fn apply_key(&mut self, mut key: Fields) -> Result<(), Refusal> {
        self.exportable = key.boolean("exportable")?.unwrap_or(self.exportable);
        self.reuse_key = key.boolean("reuse_key")?.unwrap_or(self.reuse_key);
        let (kty, size, curve) = (key.text("kty")?, key.number("key_size")?, key.text("crv")?);
        let current = match self.key {
            KeyKind::Rsa(_) => "RSA",
            KeyKind::Ec => "EC",
        };
        self.key = match kty.as_deref().unwrap_or(current) {
            "RSA" => {
                if curve.is_some() {
                    return Err(Refusal::invalid(
                        "policy.key_props.crv applies only to an EC key.",
                    ));
                }
                let kept = match self.key {
                    KeyKind::Rsa(size) => size,
                    KeyKind::Ec => 2048,
                };
                match size.unwrap_or(kept) {
                    size @ (2048 | 3072 | 4096) => KeyKind::Rsa(size),
                    _ => {
                        return Err(Refusal::invalid(
                            "policy.key_props.key_size must be 2048, 3072, or 4096 for an RSA key.",
                        ));
                    }
                }
            }
            "EC" => match (curve.as_deref(), size) {
                (None | Some("P-256"), None | Some(256)) => KeyKind::Ec,
                (None | Some("P-384"), None | Some(384))
                | (None | Some("P-521"), None | Some(521))
                | (Some("P-256K"), None | Some(256)) => {
                    return Err(Refusal::unserved(
                        "Azure Double serves only the P-256 curve for policy.key_props.crv.",
                    ));
                }
                _ => {
                    return Err(Refusal::invalid(
                        "policy.key_props.crv and policy.key_props.key_size don't name a curve.",
                    ));
                }
            },
            "RSA-HSM" | "EC-HSM" => {
                return Err(Refusal::unserved(
                    "Azure Double doesn't serve an HSM key in policy.key_props.kty.",
                ));
            }
            _ => {
                return Err(Refusal::invalid("policy.key_props.kty must be RSA or EC."));
            }
        };
        key.finish()
    }

    fn apply_x509(&mut self, mut x509: Fields) -> Result<(), Refusal> {
        if let Some(subject) = x509.text("subject")? {
            self.subject = subject;
        }
        if let Some(mut sans) = x509.object("sans")? {
            self.sans = Some(Sans {
                emails: sans.texts("emails")?.unwrap_or_default(),
                dns_names: sans.texts("dns_names")?.unwrap_or_default(),
                upns: sans.texts("upns")?.unwrap_or_default(),
                uris: sans.texts("uris")?.unwrap_or_default(),
                ip_addresses: sans.texts("ipAddresses")?.unwrap_or_default(),
            });
            sans.finish()?;
        }
        if let Some(ekus) = x509.texts("ekus")? {
            if let Some(wrong) = ekus.iter().find(|eku| arcs(eku).is_none()) {
                return Err(Refusal::invalid(format!(
                    "policy.x509_props.ekus holds '{wrong}', which isn't an object identifier."
                )));
            }
            self.ekus = ekus;
        }
        if let Some(usages) = x509.texts("key_usage")? {
            self.key_usage = usages
                .iter()
                .map(|usage| {
                    KEY_USAGES
                        .into_iter()
                        .find(|known| known.eq_ignore_ascii_case(usage))
                        .ok_or_else(|| {
                            Refusal::invalid(format!(
                                "policy.x509_props.key_usage holds '{usage}', which isn't a key usage."
                            ))
                        })
                })
                .collect::<Result<_, _>>()?;
        }
        self.validity_months = x509
            .number("validity_months")?
            .unwrap_or(self.validity_months);
        if let Some(mut constraints) = x509.object("basic_constraints")? {
            self.ca = constraints.boolean("ca")?.unwrap_or(self.ca);
            constraints.finish()?;
        }
        x509.finish()
    }

    /// What the certificate's key may do, in the order Key Vault lists operations.
    pub(crate) fn operations(&self) -> Vec<String> {
        let allows = |operation: &str| {
            self.key_usage.iter().any(|usage| {
                let operations: &[&str] = match *usage {
                    "dataEncipherment" => &["encrypt", "decrypt"],
                    "decipherOnly" => &["decrypt"],
                    "encipherOnly" => &["encrypt"],
                    "keyEncipherment" => &["wrapKey", "unwrapKey"],
                    "digitalSignature" | "nonRepudiation" | "keyCertSign" | "cRLSign" => {
                        &["sign", "verify"]
                    }
                    _ => &[],
                };
                operations.contains(&operation)
            })
        };
        // An EC key only signs and verifies.
        let served: &[&str] = match self.key {
            KeyKind::Rsa(_) => &[
                "encrypt",
                "decrypt",
                "sign",
                "verify",
                "wrapKey",
                "unwrapKey",
            ],
            KeyKind::Ec => &["sign", "verify"],
        };
        served
            .iter()
            .filter(|operation| allows(operation))
            .map(|operation| (*operation).to_owned())
            .collect()
    }

    /// The policy's JSON under the identifier `id`.
    pub(crate) fn json(&self, id: &str) -> Value {
        let mut key = json!({ "exportable": self.exportable });
        match self.key {
            KeyKind::Rsa(size) => {
                key["kty"] = json!("RSA");
                key["key_size"] = json!(size);
            }
            KeyKind::Ec => {
                key["kty"] = json!("EC");
                key["key_size"] = json!(256);
                key["crv"] = json!("P-256");
            }
        }
        key["reuse_key"] = json!(self.reuse_key);
        let mut x509 = json!({ "subject": self.subject });
        if let Some(sans) = &self.sans {
            x509["sans"] = json!({
                "emails": sans.emails,
                "dns_names": sans.dns_names,
                "upns": sans.upns,
                "uris": sans.uris,
                "ipAddresses": sans.ip_addresses,
            });
        }
        x509["ekus"] = json!(self.ekus);
        x509["key_usage"] = json!(self.key_usage);
        x509["validity_months"] = json!(self.validity_months);
        x509["basic_constraints"] = json!({ "ca": self.ca });
        let mut issuer = json!({ "name": self.issuer });
        if let Some(kind) = &self.certificate_type {
            issuer["cty"] = json!(kind);
        }
        if let Some(transparency) = self.certificate_transparency {
            issuer["cert_transparency"] = json!(transparency);
        }
        let default = [LifetimeAction {
            trigger: Trigger::Percentage(80),
            action: if self.issuer == "Unknown" {
                "EmailContacts"
            } else {
                "AutoRenew"
            },
        }];
        let actions: Vec<Value> = self
            .lifetime_actions
            .as_deref()
            .unwrap_or(&default)
            .iter()
            .map(|action| {
                let trigger = match action.trigger {
                    Trigger::Percentage(percentage) => json!({ "lifetime_percentage": percentage }),
                    Trigger::Days(days) => json!({ "days_before_expiry": days }),
                };
                json!({ "trigger": trigger, "action": { "action_type": action.action } })
            })
            .collect();
        json!({
            "id": id,
            "key_props": key,
            "secret_props": { "contentType": self.content_type.name() },
            "x509_props": x509,
            "lifetime_actions": actions,
            "issuer": issuer,
            "attributes": {
                "enabled": self.enabled,
                "created": self.created,
                "updated": self.updated,
            },
        })
    }
}

fn lifetime_action(mut input: Fields) -> Result<LifetimeAction, Refusal> {
    let missing =
        || Refusal::invalid("Each of policy.lifetime_actions must have a trigger and an action.");
    let mut trigger = input.object("trigger")?.ok_or_else(missing)?;
    let mut action = input.object("action")?.ok_or_else(missing)?;
    let when = match (
        trigger.number("lifetime_percentage")?,
        trigger.number("days_before_expiry")?,
    ) {
        (Some(percentage @ 1..=99), None) => Trigger::Percentage(percentage),
        (None, Some(days @ 1..)) => Trigger::Days(days),
        _ => {
            return Err(Refusal::invalid(
                "A lifetime action's trigger must have either a lifetime_percentage from 1 to 99 or a positive days_before_expiry.",
            ));
        }
    };
    let kind = action.text("action_type")?.ok_or_else(missing)?;
    let kind = ["AutoRenew", "EmailContacts"]
        .into_iter()
        .find(|known| known.eq_ignore_ascii_case(&kind))
        .ok_or_else(|| {
            Refusal::invalid("A lifetime action's action_type must be AutoRenew or EmailContacts.")
        })?;
    trigger.finish()?;
    action.finish()?;
    input.finish()?;
    Ok(LifetimeAction {
        trigger: when,
        action: kind,
    })
}

fn date(seconds: i64) -> Option<time::OffsetDateTime> {
    time::OffsetDateTime::from_unix_timestamp(seconds).ok()
}

/// The calendar months from `start` to `end`, both in seconds since the Unix epoch.
fn months(start: i64, end: i64) -> u32 {
    let (Some(start), Some(end)) = (date(start), date(end)) else {
        return 0;
    };
    let index = |date: time::OffsetDateTime| {
        i64::from(date.year()) * 12 + i64::from(u8::from(date.month()))
    };
    // A last month that isn't complete doesn't count, give or take the minutes by which an issuer
    // dates a certificate back.
    let complete = end.day() >= start.day();
    u32::try_from(index(end) - index(start) - i64::from(!complete)).unwrap_or(0)
}

/// The time `months` calendar months after `start`, in seconds since the Unix epoch. A day that the
/// last month doesn't have becomes its last day.
pub(crate) fn after_months(start: i64, months: u32) -> Option<i64> {
    let from = date(start)?;
    let index =
        i64::from(from.year()) * 12 + i64::from(u8::from(from.month())) - 1 + i64::from(months);
    let year = i32::try_from(index / 12).ok()?;
    let month = time::Month::try_from(u8::try_from(index % 12 + 1).ok()?).ok()?;
    let day = from.day().min(month.length(year));
    let date = time::Date::from_calendar_date(year, month, day).ok()?;
    Some(from.replace_date(date).unix_timestamp())
}

#[cfg(test)]
mod tests;
