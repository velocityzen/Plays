//! The services a receiver has, and the actions of each: what each takes
//! and gives, by the names UPnP gives them. Its description lists them, as
//! senders other than Plays ask, and an action asked without what it takes
//! is refused.

/// A service of a receiver's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Offered {
    AvTransport,
    RenderingControl,
    ConnectionManager,
}

/// An argument's name, and the state variable it's of.
type Argument = (&'static str, &'static str);

/// Something a service does.
#[derive(Debug)]
pub struct Action {
    pub name: &'static str,
    pub takes: &'static [Argument],
    pub gives: &'static [Argument],
}

const INSTANCE: Argument = ("InstanceID", "A_ARG_TYPE_InstanceID");
const CHANNEL: Argument = ("Channel", "A_ARG_TYPE_Channel");

const AV_TRANSPORT: &[Action] = &[
    Action {
        name: "SetAVTransportURI",
        takes: &[
            INSTANCE,
            ("CurrentURI", "AVTransportURI"),
            ("CurrentURIMetaData", "AVTransportURIMetaData"),
        ],
        gives: &[],
    },
    Action {
        name: "SetNextAVTransportURI",
        takes: &[
            INSTANCE,
            ("NextURI", "NextAVTransportURI"),
            ("NextURIMetaData", "NextAVTransportURIMetaData"),
        ],
        gives: &[],
    },
    Action {
        name: "GetMediaInfo",
        takes: &[INSTANCE],
        gives: &[
            ("NrTracks", "NumberOfTracks"),
            ("MediaDuration", "CurrentMediaDuration"),
            ("CurrentURI", "AVTransportURI"),
            ("CurrentURIMetaData", "AVTransportURIMetaData"),
            ("NextURI", "NextAVTransportURI"),
            ("NextURIMetaData", "NextAVTransportURIMetaData"),
            ("PlayMedium", "PlaybackStorageMedium"),
            ("RecordMedium", "RecordStorageMedium"),
            ("WriteStatus", "RecordMediumWriteStatus"),
        ],
    },
    Action {
        name: "GetTransportInfo",
        takes: &[INSTANCE],
        gives: &[
            ("CurrentTransportState", "TransportState"),
            ("CurrentTransportStatus", "TransportStatus"),
            ("CurrentSpeed", "TransportPlaySpeed"),
        ],
    },
    Action {
        name: "GetPositionInfo",
        takes: &[INSTANCE],
        gives: &[
            ("Track", "CurrentTrack"),
            ("TrackDuration", "CurrentTrackDuration"),
            ("TrackMetaData", "CurrentTrackMetaData"),
            ("TrackURI", "CurrentTrackURI"),
            ("RelTime", "RelativeTimePosition"),
            ("AbsTime", "AbsoluteTimePosition"),
            ("RelCount", "RelativeCounterPosition"),
            ("AbsCount", "AbsoluteCounterPosition"),
        ],
    },
    Action {
        name: "Play",
        takes: &[INSTANCE, ("Speed", "TransportPlaySpeed")],
        gives: &[],
    },
    Action {
        name: "Pause",
        takes: &[INSTANCE],
        gives: &[],
    },
    Action {
        name: "Stop",
        takes: &[INSTANCE],
        gives: &[],
    },
    Action {
        name: "Seek",
        takes: &[
            INSTANCE,
            ("Unit", "A_ARG_TYPE_SeekMode"),
            ("Target", "A_ARG_TYPE_SeekTarget"),
        ],
        gives: &[],
    },
];

const RENDERING_CONTROL: &[Action] = &[
    Action {
        name: "GetVolume",
        takes: &[INSTANCE, CHANNEL],
        gives: &[("CurrentVolume", "Volume")],
    },
    Action {
        name: "SetVolume",
        takes: &[INSTANCE, CHANNEL, ("DesiredVolume", "Volume")],
        gives: &[],
    },
    Action {
        name: "GetMute",
        takes: &[INSTANCE, CHANNEL],
        gives: &[("CurrentMute", "Mute")],
    },
    Action {
        name: "SetMute",
        takes: &[INSTANCE, CHANNEL, ("DesiredMute", "Mute")],
        gives: &[],
    },
];

const CONNECTION_MANAGER: &[Action] = &[Action {
    name: "GetProtocolInfo",
    takes: &[],
    gives: &[
        ("Source", "SourceProtocolInfo"),
        ("Sink", "SinkProtocolInfo"),
    ],
}];

impl Offered {
    pub const ALL: [Self; 3] = [
        Self::AvTransport,
        Self::RenderingControl,
        Self::ConnectionManager,
    ];

    /// Its name, which its URLs start with.
    pub fn name(self) -> &'static str {
        match self {
            Self::AvTransport => "AVTransport",
            Self::RenderingControl => "RenderingControl",
            Self::ConnectionManager => "ConnectionManager",
        }
    }

    /// Its type.
    pub fn kind(self) -> &'static str {
        match self {
            Self::AvTransport => "urn:schemas-upnp-org:service:AVTransport:1",
            Self::RenderingControl => "urn:schemas-upnp-org:service:RenderingControl:1",
            Self::ConnectionManager => "urn:schemas-upnp-org:service:ConnectionManager:1",
        }
    }

    pub fn actions(self) -> &'static [Action] {
        match self {
            Self::AvTransport => AV_TRANSPORT,
            Self::RenderingControl => RENDERING_CONTROL,
            Self::ConnectionManager => CONNECTION_MANAGER,
        }
    }

    pub fn action(self, name: &str) -> Option<&'static Action> {
        self.actions().iter().find(|action| action.name == name)
    }

    /// Whether what it does changes come as events.
    pub fn is_evented(self) -> bool {
        self != Self::ConnectionManager
    }

    /// The service a request's `path` is for, and what of it: `control`,
    /// `event` or `scpd.xml`.
    pub fn at(path: &str) -> Option<(Self, &str)> {
        let (name, of) = path.strip_prefix('/')?.split_once('/')?;
        let service = Self::ALL.into_iter().find(|it| it.name() == name)?;
        Some((service, of))
    }

    /// What it does, as its description lists it: each action with its
    /// arguments, and the state variables they're of.
    pub fn description(self) -> String {
        let mut actions = String::new();
        let mut variables: Vec<&str> = Vec::new();
        for action in self.actions() {
            let taken = action.takes.iter().map(|argument| (argument, "in"));
            let given = action.gives.iter().map(|argument| (argument, "out"));
            let mut arguments = String::new();
            for ((name, variable), direction) in taken.chain(given) {
                arguments.push_str(&format!(
                    "<argument><name>{name}</name><direction>{direction}</direction>\
                     <relatedStateVariable>{variable}</relatedStateVariable></argument>"
                ));
                if !variables.contains(variable) {
                    variables.push(variable);
                }
            }
            actions.push_str(&format!(
                "<action><name>{}</name><argumentList>{arguments}</argumentList></action>",
                action.name
            ));
        }
        let mut table: String = variables
            .iter()
            .map(|variable| {
                format!(
                    "<stateVariable sendEvents=\"no\"><name>{variable}</name>\
                     <dataType>{}</dataType></stateVariable>",
                    type_of(variable)
                )
            })
            .collect();
        if self.is_evented() {
            table.push_str(
                "<stateVariable sendEvents=\"yes\"><name>LastChange</name>\
                 <dataType>string</dataType></stateVariable>",
            );
        }
        format!(
            "<?xml version=\"1.0\"?><scpd xmlns=\"urn:schemas-upnp-org:service-1-0\">\
             <specVersion><major>1</major><minor>0</minor></specVersion>\
             <actionList>{actions}</actionList>\
             <serviceStateTable>{table}</serviceStateTable></scpd>"
        )
    }
}

/// The type of a state variable, as UPnP names it.
fn type_of(variable: &str) -> &'static str {
    match variable {
        "A_ARG_TYPE_InstanceID" | "NumberOfTracks" | "CurrentTrack" => "ui4",
        "RelativeCounterPosition" | "AbsoluteCounterPosition" => "i4",
        "Volume" => "ui2",
        "Mute" => "boolean",
        _ => "string",
    }
}

#[cfg(test)]
#[path = "tests/services.rs"]
mod tests;
