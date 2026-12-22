use super::*;
use crate::xml::Element;

/// Each service's description lists what it does, each argument with its
/// direction and of a variable that's in the table.
#[test]
fn a_description_lists_what_a_service_does() {
    for service in Offered::ALL {
        let description = Element::parse(&service.description()).unwrap();
        assert_eq!(description.name, "scpd");
        let table = description.child("serviceStateTable").unwrap();
        let variables: Vec<(&str, Option<&str>)> = table
            .children("stateVariable")
            .map(|it| (it.child_text("name").unwrap(), it.attribute("sendEvents")))
            .collect();
        let listed: Vec<&Element> = description
            .child("actionList")
            .unwrap()
            .children("action")
            .collect();
        assert_eq!(listed.len(), service.actions().len());
        for (listed, action) in listed.into_iter().zip(service.actions()) {
            assert_eq!(listed.child_text("name"), Some(action.name));
            let arguments: Vec<(&str, &str)> = listed
                .child("argumentList")
                .unwrap()
                .children("argument")
                .map(|it| {
                    let variable = it.child_text("relatedStateVariable").unwrap();
                    assert!(variables.iter().any(|(name, _)| *name == variable));
                    let direction = it.child_text("direction").unwrap();
                    (it.child_text("name").unwrap(), direction)
                })
                .collect();
            let taken = action.takes.iter().map(|(name, _)| (*name, "in"));
            let given = action.gives.iter().map(|(name, _)| (*name, "out"));
            assert_eq!(arguments, taken.chain(given).collect::<Vec<_>>());
        }
        let mut names: Vec<&str> = variables.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), variables.len(), "each listed once");
        let evented: Vec<_> = variables.iter().filter(|it| it.1 == Some("yes")).collect();
        match service.is_evented() {
            true => assert_eq!(evented, [&("LastChange", Some("yes"))]),
            false => assert!(evented.is_empty()),
        }
    }
}

#[test]
fn a_request_is_for_a_service_by_its_path() {
    for service in Offered::ALL {
        let path = format!("/{}/control", service.name());
        assert_eq!(Offered::at(&path), Some((service, "control")));
        assert!(service.kind().contains(service.name()));
    }
    for other in [
        "",
        "/",
        "/AVTransport",
        "/avtransport/control",
        "/Other/event",
    ] {
        assert_eq!(Offered::at(other), None, "{other}");
    }
}
