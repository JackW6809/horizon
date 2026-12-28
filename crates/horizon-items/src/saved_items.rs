//! What vanilla's codecs leave out as they decode a saved item. An upgraded
//! world can hold values no codec accepts; vanilla's next save lacks them.
//! Only the bad value goes: `Codec.unboundedMap` and `DataComponentPatch.CODEC`
//! report the error and keep the rest (`TagValueInput` takes the partial
//! result), so the stack, its count and its other components stay.
use horizon_client_core::registries::Registries;
use horizon_core::identifier::Identifier;
use horizon_core::nbt::{Compound, Tag};

/// An id `registry` holds. Deliberately unlike vanilla, which leaves out any id
/// it does not have: one in another namespace than `minecraft` counts as known,
/// so that opening a world without its mod or pack does not destroy it.
fn known(id: &str, registry: &Registries, kind: &str) -> bool {
    let Ok(id) = Identifier::parse(id) else {
        return false;
    };
    let ids = registry.ids(kind);
    id.namespace() != "minecraft" || ids.is_empty() || ids.contains(&id.to_string())
}

/// The item stacks a saved block entity, entity or player keeps, as
/// `ItemStack.CODEC` reads them against `registry` (the world's own, with its
/// packs and mods). True when something was left out.
pub fn drop_undecodable(record: &mut Tag, registry: &Registries) -> bool {
    let Tag::Compound(record) = record else {
        return false;
    };
    // A mod's record is the mod's to read.
    if matches!(record.get(&"id".into()), Some(Tag::String(id))
        if Identifier::parse(&id.to_string_lossy()).is_ok_and(|id| id.namespace() != "minecraft"))
    {
        return false;
    }
    let mut changed = false;
    for key in ["item", "Item", "RecordItem", "Book", "FireworksItem"] {
        if let Some(item) = record.get_mut(&key.into()) {
            changed |= stack(item, registry);
        }
    }
    for key in ["Items", "Inventory", "EnderItems"] {
        if let Some(Tag::List(items)) = record.get_mut(&key.into()) {
            for item in items {
                changed |= stack(item, registry);
            }
        }
    }
    if let Some(Tag::Compound(slots)) = record.get_mut(&"equipment".into()) {
        for item in slots.values_mut() {
            changed |= stack(item, registry);
        }
    }
    if let Some(Tag::List(offers)) = record
        .get_mut(&"Offers".into())
        .and_then(|offers| offers.get_mut("Recipes"))
    {
        for offer in offers {
            if let Some(sell) = offer.get_mut("sell") {
                changed |= stack(sell, registry);
            }
        }
    }
    // The vehicle a saved player rides.
    if let Some(entity) = record
        .get_mut(&"RootVehicle".into())
        .and_then(|vehicle| vehicle.get_mut("Entity"))
    {
        changed |= drop_undecodable(entity, registry);
    }
    if let Some(Tag::List(passengers)) = record.get_mut(&"Passengers".into()) {
        for passenger in passengers {
            changed |= drop_undecodable(passenger, registry);
        }
    }
    changed
}

/// One saved stack and the stacks its components hold.
fn stack(tag: &mut Tag, registry: &Registries) -> bool {
    let Tag::Compound(stack_fields) = tag else {
        return false;
    };
    let item = match stack_fields.get(&"id".into()) {
        Some(Tag::String(id)) => id.to_string_lossy(),
        _ => return false,
    };
    let Some(Tag::Compound(components)) = stack_fields.get_mut(&"components".into()) else {
        return false;
    };
    let mut changed = false;
    for key in ["minecraft:enchantments", "minecraft:stored_enchantments"] {
        // A `levels` wrapper is the form before 1.21.5, which the item reader still takes.
        let Some(Tag::Compound(levels)) = components.get_mut(&key.into()) else {
            continue;
        };
        if matches!(levels.get(&"levels".into()), Some(Tag::Compound(_))) {
            continue;
        }
        let before = levels.len();
        levels.retain(|id, _| known(&id.to_string_lossy(), registry, "minecraft:enchantment"));
        if levels.len() != before {
            changed = true;
            // An emptied map that equals the item's prototype leaves the patch.
            if levels.is_empty()
                && (key == "minecraft:enchantments" || item == "minecraft:enchanted_book")
            {
                components.remove(&key.into());
            }
        }
    }
    // `TypedEntityData.codec(EntityType.CODEC)`: no registered `id`, no component.
    if let Some(Tag::Compound(data)) = components.get(&"minecraft:entity_data".into())
        && !matches!(data.get(&"id".into()), Some(Tag::String(id))
            if known(&id.to_string_lossy(), registry, "minecraft:entity_type"))
    {
        components.remove(&"minecraft:entity_data".into());
        changed = true;
    }
    // `WrittenBookContent.CODEC`: `title` and `author` are required.
    if let Some(Tag::Compound(book)) = components.get(&"minecraft:written_book_content".into())
        && !(book.contains_key(&"title".into()) && book.contains_key(&"author".into()))
    {
        components.remove(&"minecraft:written_book_content".into());
        changed = true;
    }
    changed |= nested(components, registry);
    if changed && components.is_empty() {
        stack_fields.remove(&"components".into());
    }
    changed
}

fn nested(components: &mut Compound, registry: &Registries) -> bool {
    let mut changed = false;
    if let Some(Tag::List(entries)) = components.get_mut(&"minecraft:container".into()) {
        for entry in entries {
            if let Some(item) = entry.get_mut("item") {
                changed |= stack(item, registry);
            }
        }
    }
    for key in ["minecraft:bundle_contents", "minecraft:charged_projectiles"] {
        if let Some(Tag::List(items)) = components.get_mut(&key.into()) {
            for item in items {
                changed |= stack(item, registry);
            }
        }
    }
    if let Some(item) = components.get_mut(&"minecraft:use_remainder".into()) {
        changed |= stack(item, registry);
    }
    if let Some(Tag::Compound(sides)) = components.get_mut(&"minecraft:pot_decorations".into()) {
        for item in sides.values_mut() {
            changed |= stack(item, registry);
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_core::nbt::parse_snbt;

    fn registry() -> Registries {
        let mut registry = Registries::default();
        registry.set_enchantment_ids(vec![
            "minecraft:sharpness".into(),
            "minecraft:mending".into(),
            "pack:zap".into(),
        ]);
        registry
            .by_registry
            .entry("minecraft:entity_type".into())
            .or_default()
            .ids = vec!["minecraft:bat".into()];
        registry
    }

    /// `items` saved in a chest, decoded, equals `expected` (vanilla's
    /// `ItemStack.CODEC` re-encodes).
    fn check(items: &str, expected: &str) {
        let chest = |items: &str| {
            parse_snbt(&format!("{{id:'minecraft:chest',Items:[{items}]}}"))
                .unwrap()
                .0
        };
        let mut record = chest(items);
        assert_eq!(
            drop_undecodable(&mut record, &registry()),
            items != expected
        );
        assert_eq!(record, chest(expected));
    }

    #[test]
    fn an_unregistered_enchantment_leaves_its_siblings() {
        check(
            "{id:'minecraft:diamond_sword',count:1,components:{'minecraft:enchantments':\
             {'null':2,'minecraft:sharpness':3,'pack:zap':1},'minecraft:damage':5}}",
            "{id:'minecraft:diamond_sword',count:1,components:{'minecraft:enchantments':\
             {'minecraft:sharpness':3,'pack:zap':1},'minecraft:damage':5}}",
        );
        check(
            "{id:'minecraft:enchanted_book',count:1,components:{'minecraft:stored_enchantments':\
             {'minecraft:null':1,'minecraft:mending':1}}}",
            "{id:'minecraft:enchanted_book',count:1,components:{'minecraft:stored_enchantments':\
             {'minecraft:mending':1}}}",
        );
        // Nothing left: the empty map is the prototype's, so the patch drops it.
        check(
            "{id:'minecraft:diamond_sword',count:1,components:{'minecraft:enchantments':\
             {'minecraft:null':2}}}",
            "{id:'minecraft:diamond_sword',count:1}",
        );
        // Inside a shulker box.
        check(
            "{id:'minecraft:shulker_box',count:1,components:{'minecraft:container':[{slot:0,\
             item:{id:'minecraft:bow',count:1,components:{'minecraft:enchantments':{'null':1}}}},\
             {slot:1,item:{id:'minecraft:stone',count:2}}]}}",
            "{id:'minecraft:shulker_box',count:1,components:{'minecraft:container':[{slot:0,\
             item:{id:'minecraft:bow',count:1}},{slot:1,item:{id:'minecraft:stone',count:2}}]}}",
        );
    }

    #[test]
    fn an_unregistered_entity_type_drops_only_the_entity_data() {
        check(
            "{id:'minecraft:bat_spawn_egg',count:3,components:{'minecraft:entity_data':\
             {CustomName:'Egg 0',id:'Bat'},'minecraft:custom_name':'x'}}",
            "{id:'minecraft:bat_spawn_egg',count:3,components:{'minecraft:custom_name':'x'}}",
        );
        check(
            "{id:'minecraft:pig_spawn_egg',count:1,components:{'minecraft:entity_data':\
             {id:'minecraft:nothing'}}}",
            "{id:'minecraft:pig_spawn_egg',count:1}",
        );
        for kept in ["bat", "minecraft:bat", "mod:ghost"] {
            let egg = format!(
                "{{id:'minecraft:bat_spawn_egg',count:1,components:{{'minecraft:entity_data':\
                 {{id:'{kept}',Health:1.0f}}}}}}"
            );
            check(&egg, &egg);
        }
    }

    #[test]
    fn a_ridden_vehicles_items_are_decoded_too() {
        let player = |components: &str| {
            parse_snbt(&format!(
                "{{RootVehicle:{{Entity:{{id:'minecraft:chest_minecart',Items:[\
                 {{id:'minecraft:bow',count:1{components}}}]}}}}}}"
            ))
            .unwrap()
            .0
        };
        let mut record = player(",components:{'minecraft:enchantments':{'null':1}}");
        assert!(drop_undecodable(&mut record, &registry()));
        assert_eq!(record, player(""));
    }

    #[test]
    fn a_written_book_without_an_author_loses_only_its_content() {
        check(
            "{id:'minecraft:written_book',count:1,components:{'minecraft:written_book_content':\
             {title:{raw:''}},'minecraft:custom_name':'x'}}",
            "{id:'minecraft:written_book',count:1,components:{'minecraft:custom_name':'x'}}",
        );
        let signed = "{id:'minecraft:written_book',count:1,components:\
             {'minecraft:written_book_content':{title:{raw:''},author:''}}}";
        check(signed, signed);
    }
}
