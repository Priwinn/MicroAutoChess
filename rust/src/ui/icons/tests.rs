use super::*;

#[test]
fn components_cover_all_items() {
    for it in ItemType::all() {
        let (a, b) = item_components(it);
        match b {
            Some(b) => {
                assert_eq!(get_recipe(a, b), Some(it), "{it:?} recipe mismatch");
                assert!(basic_item_types().contains(&a) && basic_item_types().contains(&b));
            }
            None => assert!(
                basic_item_types().contains(&it),
                "{it:?} has no recipe and is not basic"
            ),
        }
    }
    assert_eq!(
        item_components(ItemType::new("kingsbane")),
        (ItemType::new("warriors_blade"), Some(ItemType::new("warriors_blade")))
    );
    assert_eq!(
        item_components(ItemType::new("furybrand")),
        (ItemType::new("huntsman_bow"), Some(ItemType::new("archmage_rod")))
    );
    assert_eq!(
        item_components(ItemType::new("warriors_blade")),
        (ItemType::new("warriors_blade"), None)
    );
}

#[test]
fn item_type_for_name_matches_observation_names() {
    // Observation.item_inventory carries enum debug names; every item
    // must round-trip through the lookup used by the inventory rows.
    let params = crate::params::default_params();
    for it in ItemType::all() {
        assert_eq!(
            item_type_for_name(&format!("{it:?}"), &params),
            Some(it),
            "{it:?} debug name must resolve"
        );
    }
    assert_eq!(
        item_type_for_name("Warrior's Blade", &params),
        Some(ItemType::new("warriors_blade"))
    );
    assert_eq!(item_type_for_name("WB", &params), Some(ItemType::new("warriors_blade")));
    assert_eq!(item_type_for_name("No Such Item", &params), None);
}
