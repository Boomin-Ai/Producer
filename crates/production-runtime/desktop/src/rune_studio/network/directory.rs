use super::*;

pub(super) fn matches_query(brand: &Value, term: &str) -> bool {
    term.is_empty()
        || ["name", "slug"].iter().any(|key| {
            brand[*key]
                .as_str()
                .is_some_and(|v| v.to_lowercase().contains(term))
        })
}

fn columns(width: f32, count: usize, compact: bool) -> usize {
    if count == 0 || compact {
        return 1;
    }
    let capacity = ((width + frame::GAP) / (218. + frame::GAP))
        .floor()
        .clamp(1., 5.) as usize;
    count.div_ceil(count.div_ceil(capacity))
}

pub(super) fn avatar(n: &Network, brand: &Value, size: f32) -> El {
    let name = brand["name"].as_str().unwrap_or("Workspace");
    let initials: String = name
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    let logo = el()
        .size(size, size)
        .radius(frame::RADIUS)
        .clip_rounded(frame::RADIUS)
        .center();
    if let Some(image) = avatar_url(brand)
        .and_then(|url| n.logos.get(url))
        .and_then(Option::as_ref)
    {
        return logo.pixels_fit(image, SurfaceFit::Fill);
    }
    let palette = [MINT, 0x99bfff, 0xf2bf84, 0xc9abff, 0xf7a9b7, 0x8dd9ed];
    let index = name
        .bytes()
        .fold(0usize, |x, c| x.wrapping_mul(31).wrapping_add(c as usize));
    let tint = palette[index % palette.len()];
    logo.fill(color(tint).alpha(0.14)).child(title(
        initials,
        (size * 0.38).clamp(10., 15.),
        680.,
        tint,
    ))
}

fn contact(
    n: &Network,
    data: &Directory,
    brand: &Value,
    studio: Option<&Value>,
    expanded: bool,
    compact: bool,
    width: f32,
) -> El {
    let name = brand["name"].as_str().unwrap_or("Connected workspace");
    let live = studio.is_some_and(|r| r["status"] == "live");
    let status = if live {
        "Live"
    } else if studio.is_some() {
        "Open"
    } else if n.sync_error.is_empty() {
        "Offline"
    } else {
        "Unknown"
    };
    let tint = if live || studio.is_some() {
        MINT
    } else {
        MUTED
    };
    let show = studio.and_then(|r| {
        [r["show_title"].as_str(), r["title"].as_str()]
            .into_iter()
            .flatten()
            .find(|t| !t.trim().is_empty())
    });
    let secondary = show
        .map(str::to_owned)
        .or_else(|| brand["slug"].as_str().map(|slug| format!("@{slug}")))
        .unwrap_or_else(|| "Connected workspace".to_owned());
    let mut body = col()
        .key(format!(
            "connection-{}",
            brand["id"].as_str().unwrap_or(name)
        ))
        .min_w(0.)
        .w(0.)
        .grow(1.)
        .padding(if compact { 5. } else { frame::INSET })
        .gap(frame::GAP)
        .radius(frame::RADIUS)
        .fill(color(theme::ROW));
    let mut identity = row()
        .min_w(0.)
        .w_full()
        .items_center()
        .gap(frame::GAP)
        .child(avatar(
            n,
            brand,
            if compact {
                23.
            } else if expanded {
                38.
            } else {
                30.
            },
        ));
    let mut names = col()
        .w(0.)
        .min_w(0.)
        .grow(1.)
        .gap(3.)
        .child(title(name, if expanded { 13. } else { 12. }, 620., TEXT).help(name));
    if !compact {
        names = names.child(title(&secondary, 11., 490., MUTED).help(secondary.clone()));
    }
    let mark = row().gap(4.).items_center().help(status).child(
        el().size(6., 6.)
            .radius(3.)
            .fill(color(if studio.is_some() { MINT } else { theme::GRIP })),
    );
    let tiny = width < 218.;
    identity = identity.child(names);
    if !expanded {
        identity = identity.child(if tiny {
            mark
        } else {
            mark.child(title(status, 11., 570., tint))
        });
    }
    body = body.child(identity);
    let key = studio
        .and_then(|r| id(&r["room_id"]))
        .filter(|&key| Some(key) != data.bound);
    if expanded || key.is_some() {
        let mut line = row().gap(4.).min_w(0.).w_full().items_center().h(26.);
        if expanded {
            line = line
                .child(frame::status(status, studio.is_some()))
                .child(el().grow(1.));
        }
        if let Some(key) = key {
            line = line.child(studio_request_button(data, key).h(25.).px(5.));
        }
        body = body.child(line);
    }
    body
}

pub(super) fn connected(s: &Studio, data: &Directory, width: f32, mut body: El) -> El {
    let n = &s.network;
    let compact = s.compact_view(PanelId::Network);
    let directory = s.panel_view(PanelId::Network) == crate::workspace::PanelView::Directory;
    let rich = s.expanded_view(PanelId::Network) || directory;
    let filter = n.filter.text.trim().trim_start_matches('@').to_lowercase();
    let mut active: Vec<_> = data
        .connections
        .iter()
        .filter(|c| c["connection"]["status"] == "active")
        .map(|c| {
            let brand = &c["counterparty"];
            let studio = if n.sync_error.is_empty() {
                connected_studio(&data.rooms, &brand["id"])
            } else {
                None
            };
            (brand, studio)
        })
        .collect();
    let count = active.len();
    let open = active.iter().filter(|(_, studio)| studio.is_some()).count();
    active.retain(|(brand, studio)| {
        (!n.open_only || studio.is_some()) && matches_query(brand, &filter)
    });
    active.sort_by_key(|(_, studio)| match studio {
        Some(r) if r["status"] == "live" => 0,
        Some(_) => 1,
        _ => 2,
    });
    if count == 0 {
        if !n.synced && !rehearsal::broadcast(s) && n.sync_error.is_empty() {
            return body.child(caption("Loading connections…"));
        }
        return body
            .child(caption("No active connections").wrap())
            .child(button(
                "network-start-search",
                "Find a workspace",
                false,
                |s| s.network.tab = 1,
            ));
    }
    let search = field("network-filter", &n.filter, |s| &mut s.network.filter)
        .label("Filter connections by name or handle")
        .placeholder("Filter connections", color(MUTED))
        .h(28.);
    let mut filters = frame::segments();
    for (value, label) in [
        (false, format!("All {count}")),
        (true, format!("Open {open}")),
    ] {
        filters = filters.child(
            button(
                if value { "network-open" } else { "network-all" },
                label,
                n.open_only == value,
                move |s| s.network.open_only = value,
            )
            .px(6.)
            .h(24.)
            .checked(n.open_only == value),
        );
    }
    if width >= 290. {
        body = body.child(
            row()
                .items_center()
                .w_full()
                .min_w(0.)
                .gap(frame::GAP)
                .child(search.w(0.).grow(1.))
                .child(filters),
        );
    } else {
        body = body.child(search).child(filters);
    }
    if active.is_empty() {
        return body.child(caption("No matches").wrap()).child(button(
            "network-clear",
            "Clear filters",
            false,
            |s| {
                s.network.filter = TextEdit::new("");
                s.network.open_only = false;
            },
        ));
    }
    let cols = columns(width, active.len(), compact || s.expanded_view(PanelId::Network));
    let w = (width + frame::GAP) / cols as f32 - frame::GAP;
    let expanded = w >= 204. && !compact && (rich || width >= 450.);
    for chunk in active.chunks(cols) {
        let mut lane = row().w_full().min_w(0.).gap(frame::GAP);
        for &(brand, studio) in chunk {
            lane = lane.child(contact(n, data, brand, studio, expanded, compact, w));
        }
        for _ in chunk.len()..cols {
            lane = lane.child(el().w(0.).grow(1.));
        }
        body = body.child(lane);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contacts_fit_their_cells_and_filter_handles() {
        assert_eq!(columns(168., 6, false), 1);
        assert_eq!(columns(570., 6, false), 2);
        assert_eq!(columns(780., 6, false), 3);
        assert_eq!(columns(1100., 6, true), 1);
        assert_eq!(columns(1024., 6, false), 3);
        assert!(matches_query(
            &json!({"name":"North","slug":"Field-Notes"}),
            "field"
        ));
    }
    #[test]
    fn private_and_unconnected_rooms_are_never_available_as_connections() {
        let mut rooms = vec![
            json!({"brand":{"id":"a"}, "visibility":"private", "status":"live","connected":true}),
            json!({"brand":{"id":"a"}, "visibility":"public", "status":"idle","connected":false}),
        ];
        assert!(connected_studio(&rooms, &json!("a")).is_none());
        rooms.push(json!({"brand":{"id":"a"}, "visibility":"connections", "status":"idle", "connected":true}));
        assert_eq!(
            connected_studio(&rooms, &json!("a")).unwrap()["status"],
            "idle"
        );
    }
}
