use producer_production_contract::{Node, Set};

pub(crate) fn generated_grid(node: &Node) -> bool {
    matches!(node.id.as_str(), "tiktok-review-grid" | "aic-brand-review-profile")
        && node.children.iter().any(|child| child.id == "review-grid-owner")
        && node.children.iter().any(|child| child.id == "review-grid-range")
}

pub(crate) fn strip_generated(set: &mut Set) {
    if let Some(review) = &set.tiktok_review {
        for id in review.layouts.keys() {
            if let Some(layout) = set.layouts.get_mut(id) {
                layout.root.children.retain(|node| !generated_grid(node));
            }
        }
    }
}
