//! Only a declared layout pair uses the stage reveal channel for rotation.
use crate::model::SetLayoutPair;
use producer_production_contract::{Carousel, Set};

pub(crate) fn for_pair<'a>(set: &'a Set, pair: &SetLayoutPair) -> Option<&'a Carousel> {
    let carousel = set.carousel.as_ref()?;
    (Carousel::COUNTS.contains(&carousel.count)
        && carousel.layouts[0] == pair.landscape
        && carousel.layouts[1] == pair.vertical)
        .then_some(carousel)
}

#[cfg(test)]
pub(crate) fn install_fixture(set: &mut Set, pair: &SetLayoutPair, count: usize) {
    let atlas = "custom-prints";
    set.carousel = Some(Carousel {
        atlas: atlas.into(),
        count,
        layouts: pair.ids().map(str::to_owned),
    });
    set.graphs.insert(
        "posts".into(),
        serde_json::from_value(serde_json::json!({
            "profile":"producer.render/1",
            "passes":[{"id":"prints", "kind":"fragment",
                "shader":"return textureSampleLevel(input0,linear_sampler,uv,0.);",
                "inputs":[{"kind":"image","asset":atlas}]}]
        }))
        .unwrap(),
    );
    for id in pair.ids() {
        set.output_graphs.insert(id.into(), "posts".into());
    }
}

#[test]
fn carousel_requires_explicit_metadata_for_the_selected_pair() {
    let mut p = crate::model::RoomProject::demo();
    let set = p.production.sets.get_mut("studio").unwrap();
    let pair = SetLayoutPair::default();
    install_fixture(set, &pair, 9);
    assert!(pair.supports_stage_look(set));
    assert_eq!(for_pair(set, &pair).unwrap().count, 9);
    let mut other = pair.clone();
    other.vertical = "other".into();
    assert!(for_pair(set, &other).is_none());
    set.carousel.as_mut().unwrap().count = 0;
    assert!(for_pair(set, &pair).is_none());
    set.carousel = None;
    assert!(for_pair(set, &pair).is_none());
    assert!(!pair.supports_stage_look(set));
}
