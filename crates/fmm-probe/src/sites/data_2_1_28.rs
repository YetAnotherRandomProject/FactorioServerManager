//! Données des points d'émission, générées par tools/probe/site_data.py (voir PROBE.md).
//! Pour chaque point (adresse non relogée), les champs Lua de l'event et le chemin de leur
//! valeur depuis l'état au point d'émission. Fichier généré : ne pas modifier à la main.

use super::{Field, Kind, Op, Proto};

#[rustfmt::skip]
pub const SITE_DATA: &[(u64, &[Field])] = &[
    // entity_spawned
    (0x172367b, &[
        Field { key: "spawner", kind: Kind::Entity("spawner_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Reg(1)], extra: &[] },
    ]),
    // pre_ghost_upgraded
    (0x1749b75, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-368), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "ghost", kind: Kind::Entity("ghost_position"), value: &[Op::Addr(-360), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "target", kind: Kind::Proto(Proto::Entity), value: &[Op::Addr(-352), Op::Ld(0, 4, false)], extra: &[] },
        Field { key: "quality", kind: Kind::Proto(Proto::Quality), value: &[Op::Addr(-350), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // player_display_resolution_changed
    (0x174eab8, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "width", kind: Kind::Int, value: &[Op::Reg(0)], extra: &[] },
    ]),
    // player_display_scale_changed
    (0x174f6ac, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_display_density_scale_changed
    (0x1750193, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_locale_changed
    (0x1750df6, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-112), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "old_locale", kind: Kind::Str, value: &[Op::Addr(-168), Op::Ld(0, 8, false)], extra: &[Op::Addr(-160), Op::Ld(0, 8, false)] },
    ]),
    // entity_died
    (0x192f768, &[
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-320), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "cause", kind: Kind::Entity("cause_position"), value: &[Op::Addr(-312), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-296), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "damage_type", kind: Kind::Proto(Proto::Damage), value: &[Op::Addr(-295), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // marked_for_deconstruction
    (0x19377b1, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-192), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-184), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // cancelled_upgrade
    (0x1938476, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-136), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-128), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "target", kind: Kind::Proto(Proto::Entity), value: &[Op::Addr(-120), Op::Ld(0, 4, false)], extra: &[] },
        Field { key: "quality", kind: Kind::Proto(Proto::Quality), value: &[Op::Addr(-118), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // cancelled_deconstruction
    (0x19743be, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-216), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-208), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // combat_robot_expired
    (0x19f6ae6, &[
        Field { key: "robot", kind: Kind::Entity("robot_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "owner", kind: Kind::Entity("owner_position"), value: &[Op::Reg(11), Op::Ld(448, 8, false)], extra: &[] },
    ]),
    // player_mined_entity
    (0x2023a50, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-168), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-176), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // robot_mined_entity
    (0x2023d3b, &[
        Field { key: "robot", kind: Kind::Entity("robot_position"), value: &[Op::Addr(-168), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-176), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // space_platform_mined_entity
    (0x2024813, &[
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-176), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // tower_mined_plant
    (0x2025280, &[
        Field { key: "tower", kind: Kind::Entity("tower_position"), value: &[Op::Reg(8)], extra: &[] },
        Field { key: "plant", kind: Kind::Entity("plant_position"), value: &[Op::Reg(11)], extra: &[] },
    ]),
    // pre_player_died
    (0x2066fd5, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "cause", kind: Kind::Entity("cause_position"), value: &[Op::Reg(1)], extra: &[] },
    ]),
    // player_died
    (0x2068a76, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-168), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "cause", kind: Kind::Entity("cause_position"), value: &[Op::Addr(-144), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // player_cancelled_crafting
    (0x206a746, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // character_corpse_expired
    (0x2070180, &[
        Field { key: "corpse", kind: Kind::Entity("corpse_position"), value: &[Op::Reg(11)], extra: &[] },
    ]),
    // player_respawned
    (0x2085d59, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(11), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // picked_up_item
    (0x22f29a9, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-128), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_repaired_entity
    (0x22f40c3, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-368), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-360), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // pre_player_mined_item
    (0x22fc805, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-240), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-232), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // player_changed_force
    (0x230fe02, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(11), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-192), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // pre_player_removed
    (0x2324010, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-216), Op::Ld(0, 8, false), Op::Add(1)], extra: &[] },
    ]),
    // player_removed
    (0x23252bc, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-216), Op::Ld(0, 8, false), Op::Add(1)], extra: &[] },
    ]),
    // research_queued
    (0x2397f6b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // train_schedule_changed
    (0x246191f, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-96), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_dropped_item
    (0x246e573, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Reg(3)], extra: &[] },
    ]),
    // player_dropped_item_into_entity
    (0x246ef7c, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Reg(1)], extra: &[] },
    ]),
    // player_placed_equipment
    (0x2475f1c, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-320), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // equipment_inserted
    (0x247696f, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(40, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_removed_equipment
    (0x24774ac, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-200), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "count", kind: Kind::Int, value: &[Op::Addr(-204), Op::Ld(0, 4, false)], extra: &[] },
    ]),
    // equipment_removed
    (0x2478043, &[
        Field { key: "count", kind: Kind::Int, value: &[Op::Addr(-204), Op::Ld(0, 4, false)], extra: &[] },
    ]),
    // pre_player_crafted_item
    (0x247da1a, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "queued_count", kind: Kind::Int, value: &[Op::Addr(-264), Op::Ld(0, 4, false)], extra: &[] },
    ]),
    // player_flipped_entity
    (0x24830cb, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-112), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // player_main_inventory_changed
    (0x248a151, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_cursor_stack_changed
    (0x248a9f9, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_armor_inventory_changed
    (0x248b28b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_gun_inventory_changed
    (0x248bb1b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_ammo_inventory_changed
    (0x248c3ab, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_trash_inventory_changed
    (0x248cc3b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // spider_command_completed
    (0x24f9535, &[
        Field { key: "vehicle", kind: Kind::Entity("vehicle_position"), value: &[Op::Addr(-64), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // pre_build
    (0x250c1c4, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-232), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "position", kind: Kind::Pos(0.00390625), value: &[Op::Reg(0), Op::Ld(0, 4, false)], extra: &[Op::Reg(0), Op::Ld(4, 4, false)] },
    ]),
    // cutscene_waypoint_reached
    (0x251ee7c, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(7), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "waypoint_index", kind: Kind::Int, value: &[Op::Reg(11), Op::Add(1)], extra: &[] },
    ]),
    // cutscene_cancelled
    (0x2520205, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // cutscene_finished
    (0x25203b1, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // rocket_launched
    (0x2544c50, &[
        Field { key: "rocket", kind: Kind::Entity("rocket_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "rocket_silo", kind: Kind::Entity("rocket_silo_position"), value: &[Op::Reg(7)], extra: &[] },
    ]),
    // unit_added_to_group
    (0x258b174, &[
        Field { key: "unit", kind: Kind::Entity("unit_position"), value: &[Op::Reg(0)], extra: &[] },
    ]),
    // unit_removed_from_group
    (0x258bc24, &[
        Field { key: "unit", kind: Kind::Entity("unit_position"), value: &[Op::Reg(0)], extra: &[] },
    ]),
    // rocket_launch_ordered
    (0x25f5f04, &[
        Field { key: "rocket", kind: Kind::Entity("rocket_position"), value: &[Op::Reg(7)], extra: &[] },
        Field { key: "rocket_silo", kind: Kind::Entity("rocket_silo_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(7), Op::Ld(344, 8, false), Op::Ld(536, 8, false), Op::Ld(1896, 8, false), Op::Ld(40, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // research_cancelled
    (0x2643d7c, &[
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-288), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-280), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // pre_surface_cleared
    (0x26ba559, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(11), Op::Add(1)], extra: &[] },
    ]),
    // surface_cleared
    (0x26bbb64, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(1), Op::Add(1)], extra: &[] },
    ]),
    // pre_surface_deleted
    (0x26c0c3e, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(1), Op::Add(1)], extra: &[] },
    ]),
    // surface_deleted
    (0x26c2a0e, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(1), Op::Add(1)], extra: &[] },
    ]),
    // forces_merged
    (0x26c5d6e, &[
        Field { key: "source_name", kind: Kind::Str, value: &[Op::Addr(-344), Op::Ld(0, 8, false)], extra: &[Op::Addr(-336), Op::Ld(0, 8, false)] },
        Field { key: "destination", kind: Kind::Force, value: &[Op::Addr(-311), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // pre_chunk_deleted
    (0x28d1d71, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(3), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
        Field { key: "positions", kind: Kind::Pos(1.0), value: &[Op::Reg(3), Op::Ld(11952, 8, false), Op::Ld(32, 4, false)], extra: &[Op::Reg(3), Op::Ld(11952, 8, false), Op::Ld(36, 4, false)] },
    ]),
    // chunk_deleted
    (0x28d3bcb, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(3), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
        Field { key: "positions", kind: Kind::Pos(1.0), value: &[Op::Addr(-312), Op::Ld(0, 8, false), Op::Ld(32, 4, false)], extra: &[Op::Addr(-312), Op::Ld(0, 8, false), Op::Ld(36, 4, false)] },
    ]),
    // player_controller_changed
    (0x28df025, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "old_type", kind: Kind::Int, value: &[Op::Reg(0)], extra: &[] },
    ]),
    // player_changed_surface
    (0x28df9ab, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
    ]),
    // space_platform_pre_mined
    (0x2929fc3, &[
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Addr(-360), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // space_platform_mined_item
    (0x292b0bf, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Addr(-440), Op::Ld(0, 8, false), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
    ]),
    // space_platform_mined_tile
    (0x292bb64, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Addr(-440), Op::Ld(0, 8, false), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
    ]),
    // segmented_unit_died
    (0x293762d, &[
        Field { key: "cause", kind: Kind::Entity("cause_position"), value: &[Op::Addr(-280), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-272), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "damage_type", kind: Kind::Proto(Proto::Damage), value: &[Op::Addr(-271), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // post_segmented_unit_died
    (0x29380e7, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Addr(-192), Op::Ld(0, 8, false), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-232), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "position", kind: Kind::Pos(0.00390625), value: &[Op::Addr(-224), Op::Ld(0, 8, false), Op::Ld(0, 4, false)], extra: &[Op::Addr(-224), Op::Ld(0, 8, false), Op::Ld(4, 4, false)] },
        Field { key: "orientation", kind: Kind::Num(2.3283064365386963e-10), value: &[Op::Addr(-224), Op::Ld(0, 8, false), Op::Ld(8, 4, false)], extra: &[] },
        Field { key: "prototype", kind: Kind::Proto(Proto::Entity), value: &[Op::Addr(-200), Op::Ld(0, 4, false)], extra: &[] },
        Field { key: "quality", kind: Kind::Proto(Proto::Quality), value: &[Op::Addr(-198), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "damage_type", kind: Kind::Proto(Proto::Damage), value: &[Op::Addr(-197), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // cargo_pod_started_ascending
    (0x295188a, &[
        Field { key: "cargo_pod", kind: Kind::Entity("cargo_pod_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // cargo_pod_finished_ascending
    (0x29534e3, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // cargo_pod_delivered_cargo
    (0x29553ef, &[
        Field { key: "cargo_pod", kind: Kind::Entity("cargo_pod_position"), value: &[Op::Reg(0)], extra: &[] },
        Field { key: "spawned_container", kind: Kind::Entity("spawned_container_position"), value: &[Op::Reg(3)], extra: &[] },
    ]),
    // cargo_pod_finished_descending
    (0x29561aa, &[
        Field { key: "cargo_pod", kind: Kind::Entity("cargo_pod_position"), value: &[Op::Reg(1)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(13), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // land_mine_armed
    (0x2966c94, &[
        Field { key: "mine", kind: Kind::Entity("mine_position"), value: &[Op::Reg(1)], extra: &[] },
    ]),
    // tower_planted_seed
    (0x296d7b5, &[
        Field { key: "tower", kind: Kind::Entity("tower_position"), value: &[Op::Reg(1)], extra: &[] },
        Field { key: "plant", kind: Kind::Entity("plant_position"), value: &[Op::Addr(-64), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // tower_pre_mined_plant
    (0x296e892, &[
        Field { key: "tower", kind: Kind::Entity("tower_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "plant", kind: Kind::Entity("plant_position"), value: &[Op::Reg(1)], extra: &[] },
    ]),
    // redo_applied
    (0x29aa025, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(7), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // undo_applied
    (0x29aace5, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(7), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // trigger_fired_artillery
    (0x29c63c6, &[
        Field { key: "entity", kind: Kind::Entity("entity_position"), value: &[Op::Reg(11)], extra: &[] },
        Field { key: "source", kind: Kind::Entity("source_position"), value: &[Op::Reg(8)], extra: &[] },
    ]),
    // surface_renamed
    (0x2b53ac7, &[
        Field { key: "surface_index", kind: Kind::Int, value: &[Op::Addr(-248), Op::Ld(0, 8, false), Op::Ld(40, 4, false), Op::Add(1)], extra: &[] },
        Field { key: "old_name", kind: Kind::Str, value: &[Op::Addr(-240), Op::Ld(0, 8, false)], extra: &[Op::Addr(-232), Op::Ld(0, 8, false)] },
        Field { key: "new_name", kind: Kind::Str, value: &[Op::Addr(-208), Op::Ld(0, 8, false)], extra: &[Op::Addr(-200), Op::Ld(0, 8, false)] },
    ]),
    // brush_cloned
    (0x2b8bd4c, &[
        Field { key: "source_offset", kind: Kind::Pos(1.0), value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(8, 4, false)], extra: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(12, 4, false)] },
        Field { key: "destination_offset", kind: Kind::Pos(1.0), value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(16, 4, false)], extra: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(20, 4, false)] },
        Field { key: "source_positions", kind: Kind::Pos(1.0), value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(48, 8, false), Op::Ld(32, 4, false)], extra: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(0, 8, false), Op::Ld(48, 8, false), Op::Ld(36, 4, false)] },
        Field { key: "destination_force", kind: Kind::Force, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(8, 1, false)], extra: &[] },
        Field { key: "clone_tiles", kind: Kind::Bool, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(48, 1, false)], extra: &[] },
        Field { key: "clone_entities", kind: Kind::Bool, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(49, 1, false)], extra: &[] },
        Field { key: "clone_decoratives", kind: Kind::Bool, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(50, 1, false)], extra: &[] },
        Field { key: "clear_destination_entities", kind: Kind::Bool, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(51, 1, false)], extra: &[] },
        Field { key: "clear_destination_decoratives", kind: Kind::Bool, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(52, 1, false)], extra: &[] },
    ]),
    // area_cloned
    (0x2b8faf4, &[
        Field { key: "destination_force", kind: Kind::Force, value: &[Op::Addr(16), Op::Ld(48, 1, false)], extra: &[] },
        Field { key: "clone_tiles", kind: Kind::Bool, value: &[Op::Addr(16), Op::Ld(88, 1, false)], extra: &[] },
        Field { key: "clone_entities", kind: Kind::Bool, value: &[Op::Addr(16), Op::Ld(89, 1, false)], extra: &[] },
        Field { key: "clone_decoratives", kind: Kind::Bool, value: &[Op::Addr(16), Op::Ld(90, 1, false)], extra: &[] },
        Field { key: "clear_destination_entities", kind: Kind::Bool, value: &[Op::Addr(16), Op::Ld(91, 1, false)], extra: &[] },
        Field { key: "clear_destination_decoratives", kind: Kind::Bool, value: &[Op::Addr(16), Op::Ld(92, 1, false)], extra: &[] },
    ]),
    // segmented_unit_damaged
    (0x2beca93, &[
        Field { key: "cause", kind: Kind::Entity("cause_position"), value: &[Op::Addr(-264), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "source", kind: Kind::Entity("source_position"), value: &[Op::Addr(-256), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-248), Op::Ld(0, 1, false)], extra: &[] },
        Field { key: "damage_type", kind: Kind::Proto(Proto::Damage), value: &[Op::Addr(-247), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // cutscene_started
    (0x2cb65d4, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // pre_player_toggled_map_editor
    (0x2cd869c, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_toggled_map_editor
    (0x2cd9058, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_used_capsule
    (0x2e7f08c, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(14), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_pipette
    (0x2e8f627, &[
        Field { key: "item", kind: Kind::Proto(Proto::Item), value: &[Op::Reg(1)], extra: &[] },
        Field { key: "quality", kind: Kind::Proto(Proto::Quality), value: &[Op::Addr(-56), Op::Ld(0, 1, false)], extra: &[] },
    ]),
    // permission_group_added
    (0x2eb8bf1, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-160), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // permission_group_deleted
    (0x2ebe586, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-184), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "group_name", kind: Kind::Str, value: &[Op::Addr(-168), Op::Ld(0, 8, false)], extra: &[Op::Addr(-160), Op::Ld(0, 8, false)] },
        Field { key: "id", kind: Kind::Int, value: &[Op::Addr(-176), Op::Ld(0, 4, false)], extra: &[] },
    ]),
    // console_command
    (0x2f6af1b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-256), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "command", kind: Kind::Str, value: &[Op::Addr(-248), Op::Ld(0, 8, false)], extra: &[Op::Addr(-240), Op::Ld(0, 8, false)] },
        Field { key: "parameters", kind: Kind::Str, value: &[Op::Addr(-216), Op::Ld(0, 8, false)], extra: &[Op::Addr(-208), Op::Ld(0, 8, false)] },
    ]),
    // force_reset
    (0x2fcc282, &[
        Field { key: "force", kind: Kind::Force, value: &[Op::Reg(8)], extra: &[] },
    ]),
    // chart_tag_added
    (0x2fe4e14, &[
        Field { key: "force", kind: Kind::Force, value: &[Op::Addr(-232), Op::Ld(0, 4, false)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-272), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // pre_entity_settings_pasted
    (0x30ae0de, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(3), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "source", kind: Kind::Entity("source_position"), value: &[Op::Addr(-144), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "destination", kind: Kind::Entity("destination_position"), value: &[Op::Addr(-112), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // entity_settings_pasted
    (0x30aeaf4, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(3), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "source", kind: Kind::Entity("source_position"), value: &[Op::Addr(-144), Op::Ld(0, 8, false)], extra: &[] },
        Field { key: "destination", kind: Kind::Entity("destination_position"), value: &[Op::Addr(-112), Op::Ld(0, 8, false)], extra: &[] },
    ]),
    // chart_tag_removed
    (0x30cc0d5, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-144), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // worker_robot_expired
    (0x34087e6, &[
        Field { key: "robot", kind: Kind::Entity("robot_position"), value: &[Op::Reg(11)], extra: &[] },
    ]),
    // player_configured_blueprint
    (0x35e38ef, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(8), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // research_moved
    (0x35f0075, &[
        Field { key: "force", kind: Kind::Force, value: &[Op::Reg(8)], extra: &[] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // lua_shortcut
    (0x35f6869, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-144), Op::Ld(0, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "prototype_name", kind: Kind::Str, value: &[Op::Addr(-136), Op::Ld(0, 8, false)], extra: &[Op::Addr(-128), Op::Ld(0, 8, false)] },
    ]),
    // player_music_changed
    (0x35f8b31, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-128), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // gui_text_changed
    (0x35feb86, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-168), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "text", kind: Kind::Str, value: &[Op::Addr(-152), Op::Ld(0, 8, false)], extra: &[Op::Addr(-144), Op::Ld(0, 8, false)] },
    ]),
    // gui_click
    (0x3603f7b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "button", kind: Kind::Int, value: &[Op::Reg(8)], extra: &[] },
    ]),
    // gui_confirmed
    (0x3604a92, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(12), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // gui_inventory_action
    (0x3605b5f, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "alt", kind: Kind::Bool, value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(32, 1, false)], extra: &[] },
        Field { key: "control", kind: Kind::Bool, value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(33, 1, false)], extra: &[] },
        Field { key: "shift", kind: Kind::Bool, value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(34, 1, false)], extra: &[] },
        Field { key: "item", kind: Kind::Proto(Proto::Item), value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(38, 2, false)], extra: &[] },
        Field { key: "quality", kind: Kind::Proto(Proto::Quality), value: &[Op::Addr(-56), Op::Ld(0, 8, false), Op::Ld(40, 4, false)], extra: &[] },
    ]),
    // string_translated
    (0x360734f, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-480), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "result", kind: Kind::Str, value: &[Op::Addr(-368), Op::Ld(0, 8, false)], extra: &[Op::Addr(-360), Op::Ld(0, 8, false)] },
    ]),
    // player_clicked_gps_tag
    (0x36082e1, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-256), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "position", kind: Kind::Pos(0.00390625), value: &[Op::Addr(-152), Op::Ld(0, 4, false)], extra: &[Op::Addr(-148), Op::Ld(0, 4, false)] },
        Field { key: "surface", kind: Kind::Str, value: &[Op::Addr(-144), Op::Ld(0, 8, false)], extra: &[Op::Addr(-136), Op::Ld(0, 8, false)] },
    ]),
    // gui_hover
    (0x360bf33, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(12), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // gui_leave
    (0x360c8f3, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(12), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // achievement_gained
    (0x360d2b4, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(12), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_input_method_changed
    (0x3612a8b, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(2), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_toggled_alt_mode
    (0x361349f, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(3), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_used_spidertron_remote
    (0x361e3ec, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-64), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_created
    (0x36203db, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_joined_game
    (0x3620c4d, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-104), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // udp_packet_received
    (0x36240bb, &[
        Field { key: "payload", kind: Kind::Str, value: &[Op::Addr(-184), Op::Ld(0, 8, false)], extra: &[Op::Addr(-176), Op::Ld(0, 8, false)] },
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-192), Op::Ld(0, 2, false), Op::Add(1)], extra: &[] },
    ]),
    // player_kicked
    (0x36416ad, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-216), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "by_player", kind: Kind::Int, value: &[Op::Addr(-208), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "reason", kind: Kind::Str, value: &[Op::Addr(-200), Op::Ld(0, 8, false)], extra: &[Op::Addr(-192), Op::Ld(0, 8, false)] },
    ]),
    // player_banned
    (0x3642eb8, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-240), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "player_name", kind: Kind::Str, value: &[Op::Addr(-224), Op::Ld(0, 8, false)], extra: &[Op::Addr(-216), Op::Ld(0, 8, false)] },
        Field { key: "by_player", kind: Kind::Int, value: &[Op::Addr(-232), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "reason", kind: Kind::Str, value: &[Op::Addr(-192), Op::Ld(0, 8, false)], extra: &[Op::Addr(-184), Op::Ld(0, 8, false)] },
    ]),
    // player_unbanned
    (0x36444e9, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Addr(-208), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "player_name", kind: Kind::Str, value: &[Op::Addr(-192), Op::Ld(0, 8, false)], extra: &[Op::Addr(-184), Op::Ld(0, 8, false)] },
        Field { key: "by_player", kind: Kind::Int, value: &[Op::Addr(-200), Op::Ld(0, 8, false), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
        Field { key: "reason", kind: Kind::Str, value: &[Op::Addr(-160), Op::Ld(0, 8, false)], extra: &[Op::Addr(-152), Op::Ld(0, 8, false)] },
    ]),
    // player_muted
    (0x3647357, &[
        Field { key: "player_index", kind: Kind::Int, value: &[Op::Reg(0), Op::Ld(40, 2, false), Op::Add(1)], extra: &[] },
    ]),
];
