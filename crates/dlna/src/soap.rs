//! UPnP actions, which are SOAP requests over HTTP.
//!
//! Each action is a POST request to the control address of a service. A device
//! that refuses an action answers with a [`Fault`].

use std::time::Duration;

use crate::device::Service;
use crate::error::{Error, Result};
use crate::http::{self, Url};
use crate::xml::{Element, escape};

/// How long a device has to answer an action. Some fetch what they're
/// given before answering SetAVTransportURI.
pub const ANSWER: Duration = Duration::from_secs(10);

const ENVELOPE: &str = "http://schemas.xmlsoap.org/soap/envelope/";
const ENCODING: &str = "http://schemas.xmlsoap.org/soap/encoding/";

/// The reason that a renderer refused an action, based on the UPnP error code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fault {
    /// The renderer does not have this action (401).
    InvalidAction,
    /// The arguments are wrong (402).
    InvalidArgs,
    /// The action failed (501).
    ActionFailed,
    /// The value of an argument is wrong or out of range (600 and 601).
    InvalidValue,
    /// The renderer does not support this optional action (602).
    NotImplemented,
    /// The action is not possible in the current state (701). For example,
    /// there is no media to play.
    TransitionNotAvailable,
    /// There is nothing to play (702).
    NoContents,
    /// The renderer cannot read the media (703).
    ReadError,
    /// The renderer does not support the format (704).
    FormatNotSupported,
    /// Another program has locked the renderer (705).
    TransportLocked,
    /// The renderer does not support this kind of seek (710).
    SeekModeNotSupported,
    /// The position of the seek is not valid (711).
    IllegalSeekTarget,
    /// The renderer does not support the MIME type (714).
    IllegalMimeType,
    /// The media is busy (715).
    ContentBusy,
    /// The renderer cannot find the media (716).
    ResourceNotFound,
    /// The renderer does not support this playback speed (717).
    PlaySpeedNotSupported,
    /// The instance does not exist (718 for `AVTransport`, 702 for
    /// `RenderingControl`).
    InvalidInstanceId,
    /// Another error code.
    Other,
}

impl Fault {
    /// Returns the meaning of `code` for this `service`. The codes from 700
    /// have a different meaning in each service.
    pub fn from_code(service: &str, code: u16) -> Self {
        let rendering = service.contains(":RenderingControl:");
        match code {
            401 => Self::InvalidAction,
            402 => Self::InvalidArgs,
            501 => Self::ActionFailed,
            600 | 601 => Self::InvalidValue,
            602 => Self::NotImplemented,
            702 if rendering => Self::InvalidInstanceId,
            _ if rendering => Self::Other,
            701 => Self::TransitionNotAvailable,
            702 => Self::NoContents,
            703 => Self::ReadError,
            704 => Self::FormatNotSupported,
            705 => Self::TransportLocked,
            710 => Self::SeekModeNotSupported,
            711 => Self::IllegalSeekTarget,
            714 => Self::IllegalMimeType,
            715 => Self::ContentBusy,
            716 => Self::ResourceNotFound,
            717 => Self::PlaySpeedNotSupported,
            718 => Self::InvalidInstanceId,
            _ => Self::Other,
        }
    }

    /// Its number from `service`.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn code(self, service: &str) -> u16 {
        match self {
            Self::InvalidAction => 401,
            Self::InvalidArgs => 402,
            Self::ActionFailed | Self::Other => 501,
            Self::InvalidValue => 601,
            Self::NotImplemented => 602,
            Self::TransitionNotAvailable => 701,
            Self::NoContents => 702,
            Self::ReadError => 703,
            Self::FormatNotSupported => 704,
            Self::TransportLocked => 705,
            Self::SeekModeNotSupported => 710,
            Self::IllegalSeekTarget => 711,
            Self::IllegalMimeType => 714,
            Self::ContentBusy => 715,
            Self::ResourceNotFound => 716,
            Self::PlaySpeedNotSupported => 717,
            Self::InvalidInstanceId if service.contains(":RenderingControl:") => 702,
            Self::InvalidInstanceId => 718,
        }
    }

    /// What UPnP calls it.
    #[cfg(any(test, feature = "receiver"))]
    pub(crate) fn said(self) -> &'static str {
        match self {
            Self::InvalidAction => "Invalid Action",
            Self::InvalidArgs => "Invalid Args",
            Self::ActionFailed => "Action Failed",
            Self::InvalidValue => "Argument Value Out of Range",
            Self::NotImplemented => "Optional Action Not Implemented",
            Self::TransitionNotAvailable => "Transition not available",
            Self::NoContents => "No contents",
            Self::ReadError => "Read error",
            Self::FormatNotSupported => "Format not supported for playback",
            Self::TransportLocked => "Transport is locked",
            Self::SeekModeNotSupported => "Seek mode not supported",
            Self::IllegalSeekTarget => "Illegal seek target",
            Self::IllegalMimeType => "Illegal MIME-type",
            Self::ContentBusy => "Content BUSY",
            Self::ResourceNotFound => "Resource not found",
            Self::PlaySpeedNotSupported => "Play speed not supported",
            Self::InvalidInstanceId => "Invalid InstanceID",
            Self::Other => "Refused",
        }
    }
}

/// What an action gave back, by name.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Answer(pub Vec<(String, String)>);

impl Answer {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

fn envelope(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"{ENVELOPE}\" s:encodingStyle=\"{ENCODING}\">\
         <s:Body>{body}</s:Body></s:Envelope>"
    )
}

fn arguments(args: &[(&str, &str)]) -> String {
    args.iter()
        .map(|(name, value)| format!("<{name}>{}</{name}>", escape(value)))
        .collect()
}

/// Have `service` do `action` with `args`, waiting up to `timeout`.
pub fn call(
    service: &Service,
    action: &str,
    args: &[(&str, &str)],
    timeout: Duration,
) -> Result<Answer> {
    let url = Url::parse(&service.control)
        .ok_or_else(|| Error::protocol(format!("a control URL {:?}", service.control)))?;
    let body = envelope(&format!(
        "<u:{action} xmlns:u=\"{}\">{}</u:{action}>",
        escape(&service.kind),
        arguments(args)
    ));
    let soap_action = format!("\"{}#{action}\"", service.kind);
    let response = http::request(
        "POST",
        &url,
        &[
            ("Content-Type", "text/xml; charset=\"utf-8\""),
            ("SOAPAction", &soap_action),
        ],
        body.as_bytes(),
        timeout,
    )?;
    let status = response.head.status().unwrap_or_default();
    let envelope = Element::parse(&response.text());
    if let Ok(envelope) = &envelope
        && let Some(error) = envelope.find("UPnPError")
    {
        let code = error
            .child_text("errorCode")
            .and_then(|code| code.parse().ok())
            .unwrap_or_default();
        let description = error.child_text("errorDescription").unwrap_or_default();
        log::debug!("dlna: {action} refused: {code} {description}");
        return Err(Error::Upnp {
            action: action.to_owned(),
            fault: Fault::from_code(&service.kind, code),
            code,
            description: description.to_owned(),
        });
    }
    if status != 200 {
        return Err(Error::Http {
            request: action.to_owned(),
            status,
        });
    }
    let envelope = envelope.map_err(|err| Error::protocol(format!("{action}'s answer: {err}")))?;
    let answer = envelope
        .child("Body")
        .and_then(|body| body.children.first())
        .ok_or_else(|| Error::protocol(format!("{action}'s answer is empty")))?;
    Ok(Answer(
        answer
            .children
            .iter()
            .map(|out| (out.name.clone(), out.text().to_owned()))
            .collect(),
    ))
}

/// A call as a device takes it.
#[cfg(any(test, feature = "receiver"))]
pub fn read_call(message: &http::Message) -> Option<crate::receiver::Call> {
    let header = message.header("SOAPAction")?.trim_matches('"');
    let (kind, action) = header.rsplit_once('#')?;
    let envelope = Element::parse(&message.text()).ok()?;
    let call = envelope.child("Body")?.children.first()?;
    if call.name != action {
        return None;
    }
    let args = call
        .children
        .iter()
        .map(|arg| (arg.name.clone(), arg.text.clone()))
        .collect();
    Some(crate::receiver::Call {
        service: kind.to_owned(),
        action: action.to_owned(),
        args,
        at: std::time::Instant::now(),
    })
}

/// The answer to `action`, as a device gives it.
#[cfg(any(test, feature = "receiver"))]
pub fn answer(kind: &str, action: &str, out: &[(&str, &str)]) -> String {
    envelope(&format!(
        "<u:{action}Response xmlns:u=\"{kind}\">{}</u:{action}Response>",
        arguments(out)
    ))
}

/// A refusal, as a device gives it, with HTTP's 500.
#[cfg(any(test, feature = "receiver"))]
pub fn fault(code: u16, description: &str) -> String {
    envelope(&format!(
        "<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring>\
         <detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\">\
         <errorCode>{code}</errorCode><errorDescription>{}</errorDescription>\
         </UPnPError></detail></s:Fault>",
        escape(description)
    ))
}

#[cfg(test)]
#[path = "tests/soap.rs"]
mod tests;
