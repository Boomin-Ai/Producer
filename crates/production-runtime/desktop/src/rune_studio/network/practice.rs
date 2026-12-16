//! Local directory for the private Broadcast House rehearsal. No IDs from the
//! connected workspace or guest links are used here. Each desk can reset it.
use super::*;
use std::sync::OnceLock;

fn brand(i: u128, name: &str) -> Value {
    json!({"id": Uuid::from_u128(i), "name":name, "slug":name.to_lowercase().replace(' ', "-")})
}

fn sample() -> Directory {
    let mut data = Directory::default();
    for (i, name) in [
        "Field Notes",
        "The Brief",
        "Soundstage",
        "After Hours",
        "Signal House",
        "Frame Lab",
    ]
    .into_iter()
    .enumerate()
    {
        let workspace = brand(i as u128 + 1, name);
        data.connections
            .push(json!({"connection":{"status":"active"},"counterparty": workspace}));
        if let Some(title) = ["Open mic", "Morning brief", "Sound check"].get(i) {
            data.rooms.push(
                json!({"room_id":Uuid::from_u128(i as u128 + 101), "title":title, "brand":workspace,
                "status":"idle","connected":true, "visibility":"connections"}),
            );
        }
    }
    data.incoming.push(
        json!({"id":Uuid::from_u128(201), "brand":brand(11,"Studio West"), "status":"invited"}),
    );
    data.studio_requests = Some(vec![
        json!({"id":Uuid::from_u128(202),"direction":"incoming","status":"pending",
        "counterparty":brand(6,"Frame Lab"),"title":"Attention Is Currency"}),
    ]);
    data
}

pub(super) fn directory(n: &Network) -> &Directory {
    static INITIAL: OnceLock<Directory> = OnceLock::new();
    n.practice
        .as_ref()
        .unwrap_or_else(|| INITIAL.get_or_init(sample))
}

pub(super) fn apply(n: &mut Network, task: Task) {
    let data = n.practice.get_or_insert_with(sample);
    let response = match task {
        Task::Search(q) => {
            let term = q.trim_start_matches('@').to_lowercase();
            n.found = data
                .connections
                .iter()
                .map(|c| &c["counterparty"])
                .chain(data.incoming.iter().map(|r| &r["brand"]))
                .filter(|b| super::directory::matches_query(b, &term))
                .cloned()
                .collect();
            n.searched = q;
            ""
        }
        Task::Respond(key, action) => {
            if let Some(i) = data.incoming.iter().position(|r| id(&r["id"]) == Some(key)) {
                let row = data.incoming.remove(i);
                if action == "accept" {
                    data.connections.push(
                        json!({"connection":{"status":"active"},"counterparty":row["brand"]}),
                    );
                }
            }
            "Sample connections updated"
        }
        Task::RequestStudio(key) => {
            if let Some(room) = data.rooms.iter().find(|r| id(&r["room_id"]) == Some(key)) {
                data.studio_requests
                    .get_or_insert_default()
                    .push(json!({"id":Uuid::new_v4(),
                    "room_id": key,"counterparty":room["brand"],"title":room["title"],
                    "direction":"outgoing","status":"pending"}));
            }
            "Practice request saved locally"
        }
        Task::RespondStudio(key, action) => {
            if let Some(r) = data
                .studio_requests
                .iter_mut()
                .flatten()
                .find(|r| id(&r["id"]) == Some(key))
            {
                r["status"] = json!(match action {
                    "approve" => "approved",
                    "decline" => "declined",
                    _ => "withdrawn",
                });
            }
            "Sample studio request updated"
        }
        _ => "Unavailable in rehearsal",
    };
    n.notice = response.to_string();
}

#[test]
fn practice_is_local_and_never_marks_a_contact_live() {
    let mut network = Network::default();
    assert!(directory(&network)
        .rooms
        .iter()
        .all(|r| r["status"] == "idle"));
    apply(&mut network, Task::Search("@frame-lab".into()));
    assert_eq!(network.found.len(), 1);
    apply(&mut network, Task::RequestStudio(Uuid::from_u128(101)));
    let request = studio_outgoing(directory(&network), Uuid::from_u128(101)).unwrap();
    let key = id(&request["id"]).unwrap();
    apply(&mut network, Task::RespondStudio(key, "withdraw"));
    assert!(studio_outgoing(directory(&network), Uuid::from_u128(101)).is_none());
    apply(&mut network, Task::Respond(Uuid::from_u128(201), "accept"));
    assert_eq!(directory(&network).connections.len(), 7);
    assert_eq!(directory(&Network::default()).connections.len(), 6);
    assert!(
        network.data.connections.is_empty()
            && network.action.is_none()
            && network.refresh.is_none()
    );
}
