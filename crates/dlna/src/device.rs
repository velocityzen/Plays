//! A renderer, as its device description describes it.

use std::net::SocketAddr;
use std::time::Duration;

use network::Identified;

use crate::error::{Error, Result};
use crate::http::{self, Url};
use crate::media::Capability;
use crate::soap;
use crate::xml::Element;

/// How long a device has to give its description.
const DESCRIBE: Duration = Duration::from_secs(5);

/// A media renderer on the network.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Device {
    /// The unique device name (UDN), which starts with `uuid:`. It does not
    /// change.
    pub id: String,
    /// The name of the renderer, as text for the user.
    pub name: String,
    /// The name of the manufacturer.
    pub manufacturer: String,
    /// The name of the model.
    pub model: String,
    /// The address of the device description.
    pub location: String,
    /// The icons of the renderer.
    pub icons: Vec<Icon>,
    /// The service that controls playback.
    pub av_transport: Service,
    /// The service that controls the volume, if there is one.
    pub rendering_control: Option<Service>,
    /// The service that lists the supported formats, if there is one.
    pub connection_manager: Option<Service>,
}

impl Identified for Device {
    fn id(&self) -> &str {
        &self.id
    }
}

/// A service of a renderer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Service {
    /// The type of the service, such as
    /// `urn:schemas-upnp-org:service:AVTransport:1`.
    pub kind: String,
    /// The address that receives the actions.
    pub control: String,
    /// The address to subscribe to events, if the service has events.
    pub events: Option<String>,
}

/// An icon of a renderer.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Icon {
    /// The MIME type of the image.
    pub mime: String,
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The address of the image.
    pub url: String,
}

/// `device` and those inside it, depth first.
fn devices<'a>(device: &'a Element, all: &mut Vec<&'a Element>) {
    all.push(device);
    for inner in device
        .child("deviceList")
        .into_iter()
        .flat_map(|list| list.children("device"))
    {
        devices(inner, all);
    }
}

/// The service of `device` whose type is `name`, of any version.
fn service<'a>(device: &'a Element, name: &str) -> Option<&'a Element> {
    let kind = format!(":service:{name}:");
    device
        .child("serviceList")?
        .children("service")
        .find(|service| {
            service
                .child_text("serviceType")
                .is_some_and(|it| it.contains(&kind))
        })
}

/// Whether `kind` reads as a UPnP type, `urn:schemas-upnp-org:service:…`,
/// and so goes into a request as it is.
fn is_type(kind: &str) -> bool {
    !kind.is_empty()
        && kind
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ":.-_".contains(c))
}

fn text(element: &Element, name: &str) -> String {
    element.child_text(name).unwrap_or_default().to_owned()
}

impl Device {
    /// Fetches and reads the device description at `location`.
    ///
    /// # Errors
    ///
    /// Returns an error if the description cannot be fetched or is not valid.
    pub fn describe(location: &str) -> Result<Self> {
        let url = Url::parse(location)
            .ok_or_else(|| Error::protocol(format!("a location {location:?}")))?;
        let response = http::request("GET", &url, &[], &[], DESCRIBE)?;
        let status = response.head.status().unwrap_or_default();
        if status != 200 {
            return Err(Error::Http {
                request: "the description".into(),
                status,
            });
        }
        Self::from_description(&response.text(), location)
    }

    /// Reads a device description that was fetched from `location`.
    ///
    /// The renderer can be inside another device, as in Sonos speakers.
    ///
    /// # Errors
    ///
    /// Returns an error if the description is not valid, or if it contains no
    /// renderer.
    pub fn from_description(description: &str, location: &str) -> Result<Self> {
        let root = Element::parse(description).map_err(Error::protocol)?;
        let origin = Url::parse(location)
            .ok_or_else(|| Error::protocol(format!("a location {location:?}")))?;
        let base = root
            .child_text("URLBase")
            .and_then(Url::parse)
            .unwrap_or_else(|| origin.clone());
        let mut all = Vec::new();
        devices(
            root.child("device")
                .ok_or_else(|| Error::protocol("a description without a device"))?,
            &mut all,
        );
        let renderer = all
            .iter()
            .find(|device| {
                device
                    .child_text("deviceType")
                    .is_some_and(|kind| kind.contains(":device:MediaRenderer:"))
            })
            .or_else(|| {
                all.iter()
                    .find(|device| service(device, "AVTransport").is_some())
            })
            .ok_or_else(|| Error::protocol("not a media renderer"))?;
        // Only the device the description came from is asked anything: a
        // URL to elsewhere, on this computer say, is no URL of its own. It's
        // reached as the description was, in the zone that has.
        let url = |reference: &str| {
            base.join(reference)
                .filter(|url| url.same_host(&origin))
                .map(|url| {
                    Url {
                        host: origin.host.clone(),
                        ..url
                    }
                    .to_string()
                })
        };
        // The renderer's own, or failing that, any device's.
        let find = |name: &str| {
            let found = service(renderer, name)
                .or_else(|| all.iter().find_map(|device| service(device, name)))?;
            Some(Service {
                kind: Some(text(found, "serviceType")).filter(|kind| is_type(kind))?,
                control: url(found.child_text("controlURL")?)?,
                events: found
                    .child_text("eventSubURL")
                    .filter(|events| !events.is_empty())
                    .and_then(url),
            })
        };
        let icons = renderer
            .child("iconList")
            .or_else(|| all[0].child("iconList"))
            .into_iter()
            .flat_map(|list| list.children("icon"))
            .filter_map(|icon| {
                Some(Icon {
                    mime: text(icon, "mimetype"),
                    width: icon.child_text("width")?.parse().ok()?,
                    height: icon.child_text("height")?.parse().ok()?,
                    url: url(icon.child_text("url")?)?,
                })
            })
            .collect();
        Ok(Self {
            id: text(renderer, "UDN"),
            name: network::shown_name(&text(renderer, "friendlyName")),
            manufacturer: text(renderer, "manufacturer"),
            model: text(renderer, "modelName"),
            location: location.to_owned(),
            icons,
            av_transport: find("AVTransport")
                .ok_or_else(|| Error::protocol("a renderer without AVTransport"))?,
            rendering_control: find("RenderingControl"),
            connection_manager: find("ConnectionManager"),
        })
    }

    /// Asks the renderer which formats it plays.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer does not have this service, refuses,
    /// or does not answer in time.
    pub fn capabilities(&self) -> Result<Vec<Capability>> {
        let service = self
            .connection_manager
            .as_ref()
            .ok_or(Error::Unsupported("ConnectionManager"))?;
        let answer = soap::call(service, "GetProtocolInfo", &[], soap::ANSWER)?;
        Ok(Capability::parse_list(
            answer.get("Sink").unwrap_or_default(),
        ))
    }

    /// Returns the address of the service that controls playback.
    ///
    /// Returns `None` if the description contains a host name instead of an
    /// address. This function does not look up host names. For a link-local
    /// address, the result includes the network interface.
    pub fn address(&self) -> Option<SocketAddr> {
        Url::parse(&self.av_transport.control)?
            .authority()
            .parse()
            .ok()
    }

    /// Returns the largest icon.
    pub fn icon(&self) -> Option<&Icon> {
        self.icons
            .iter()
            .max_by_key(|icon| u64::from(icon.width) * u64::from(icon.height))
    }
}

#[cfg(test)]
#[path = "tests/device_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/device.rs"]
mod tests;
