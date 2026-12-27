//! The Secret Service, over the session's D-Bus: each secret an item in
//! the default collection, found by its attributes, the service and
//! account, and sent as it is, over a plain session, as the bus is the
//! user's own. A collection that's locked isn't unlocked, which would ask
//! for a password: it's taken as there being none to keep secrets in.

use std::collections::HashMap;

use serde::Serialize;
use serde::de::DeserializeOwned;
use zbus::{Connection, DynamicType, OwnedObjectPath, OwnedVariant, Type, Variant, block_on};

use crate::Error;

const BUS: &str = "org.freedesktop.secrets";
const SERVICE: &str = "/org/freedesktop/secrets";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";
const SERVICE_INTERFACE: &str = "org.freedesktop.Secret.Service";
const COLLECTION_INTERFACE: &str = "org.freedesktop.Secret.Collection";
const ITEM_INTERFACE: &str = "org.freedesktop.Secret.Item";
/// What's returned where nothing waits on the user.
const NO_PROMPT: &str = "/";

/// A secret as it's sent: its session, parameters, value and type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

/// The bus, and a session on it to send secrets over.
struct Opened {
    connection: Connection,
    session: OwnedObjectPath,
}

impl Opened {
    /// Does `work` over a session, which is closed after it, and waits for
    /// both.
    fn with<T>(work: impl AsyncFnOnce(&Self) -> Result<T, Error>) -> Result<T, Error> {
        block_on(async {
            let opened = Self::new().await?;
            let done = work(&opened).await;
            opened.close().await;
            done
        })
    }

    async fn new() -> Result<Self, Error> {
        let connection = Connection::session().await?;
        let (_, session): (OwnedVariant, OwnedObjectPath) = call(
            &connection,
            SERVICE,
            SERVICE_INTERFACE,
            "OpenSession",
            &("plain", Variant::from("")),
        )
        .await?;
        Ok(Self {
            connection,
            session,
        })
    }

    /// The item kept for `service` and `account`, if there's one.
    async fn item(&self, service: &str, account: &str) -> Result<Option<OwnedObjectPath>, Error> {
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = call(
            &self.connection,
            SERVICE,
            SERVICE_INTERFACE,
            "SearchItems",
            &(attributes(service, account),),
        )
        .await?;
        match unlocked.into_iter().next() {
            Some(item) => Ok(Some(item)),
            None if locked.is_empty() => Ok(None),
            None => Err(Error::new("the keyring is locked")),
        }
    }

    async fn close(self) {
        // Not closed, it goes with the bus all the same.
        let _: Result<(), Error> = call(
            &self.connection,
            self.session.as_str(),
            "org.freedesktop.Secret.Session",
            "Close",
            &(),
        )
        .await;
    }
}

pub(crate) fn get(service: &str, account: &str) -> Result<Option<String>, Error> {
    Opened::with(async |opened| {
        let Some(item) = opened.item(service, account).await? else {
            return Ok(None);
        };
        let (secret,): (Secret,) = call(
            &opened.connection,
            item.as_str(),
            ITEM_INTERFACE,
            "GetSecret",
            &(&opened.session,),
        )
        .await?;
        String::from_utf8(secret.2)
            .map(Some)
            .map_err(|_| Error::new("what's kept isn't text"))
    })
}

pub(crate) fn set(service: &str, account: &str, label: &str, secret: &str) -> Result<(), Error> {
    Opened::with(async |opened| {
        let properties: HashMap<&str, Variant<'_>> = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Variant::from(label)),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Variant::from(attributes(service, account)),
            ),
        ]);
        let secret: Secret = (
            opened.session.clone(),
            Vec::new(),
            secret.as_bytes().to_vec(),
            "text/plain".into(),
        );
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = call(
            &opened.connection,
            DEFAULT,
            COLLECTION_INTERFACE,
            "CreateItem",
            &(properties, secret, true),
        )
        .await?;
        no_prompt(&prompt)
    })
}

pub(crate) fn delete(service: &str, account: &str) -> Result<(), Error> {
    Opened::with(async |opened| {
        let Some(item) = opened.item(service, account).await? else {
            return Ok(());
        };
        let (prompt,): (OwnedObjectPath,) = call(
            &opened.connection,
            item.as_str(),
            ITEM_INTERFACE,
            "Delete",
            &(),
        )
        .await?;
        no_prompt(&prompt)
    })
}

/// What an item is found by: Plays', the service's and the account's.
fn attributes<'a>(service: &'a str, account: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([
        ("application", "plays"),
        ("service", service),
        ("account", account),
    ])
}

/// Done, unless the user would be asked first.
fn no_prompt(prompt: &OwnedObjectPath) -> Result<(), Error> {
    if prompt.as_str() == NO_PROMPT {
        Ok(())
    } else {
        Err(Error::new("the keyring asks to be unlocked"))
    }
}

/// `method` of `interface` at `path`, called with `body`.
async fn call<B, R>(
    connection: &Connection,
    path: &str,
    interface: &str,
    method: &str,
    body: &B,
) -> Result<R, Error>
where
    B: Serialize + DynamicType,
    R: DeserializeOwned + Type,
{
    let reply = connection
        .call_method(Some(BUS), path, Some(interface), method, body)
        .await?;
    Ok(reply.body().deserialize()?)
}

impl From<zbus::Error> for Error {
    fn from(err: zbus::Error) -> Self {
        Self::new(format!("the Secret Service: {err}"))
    }
}

#[cfg(test)]
#[path = "tests/keychain+linux.rs"]
mod tests;
