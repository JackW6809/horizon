//! Records past Horizon's own limits, and records that exist but cannot be read.
use super::*;

/// Past [`Limits::saved`]'s 32 MiB, and past the 1 MiB stored size that sends a record to `c.X.Z.mcc`.
fn large_chest() -> Tag {
    let mut noise = 0x2545_f491_4f6c_dd1d_u64;
    let mut incompressible = vec![0; 3 << 19];
    for byte in &mut incompressible {
        noise ^= noise << 13;
        noise ^= noise >> 7;
        noise ^= noise << 17;
        *byte = noise as u8;
    }
    let mut item = horizon_core::nbt::parse_snbt(r#"{Slot:3b,id:"minecraft:apple",count:5}"#)
        .unwrap()
        .0;
    let Tag::Compound(fields) = &mut item else {
        unreachable!()
    };
    let data = Tag::compound([
        ("noise", Tag::ByteArray(incompressible)),
        ("zeros", Tag::ByteArray(vec![0; 40 << 20])),
    ]);
    fields.insert(
        "components".into(),
        Tag::compound([("minecraft:custom_data", data)]),
    );
    item
}

#[test]
fn a_chunk_past_32_mib_loads_saves_and_loads_again() {
    let Some(root) = std::env::var_os("HORIZON_TEST_RESOURCES").map(PathBuf::from) else {
        return;
    };
    let assets = crate::assets::Assets::load(&root).expect("assets");
    let biomes = Biomes::load(&horizon_assets::resource_source::ResourceRoot::directory(
        root,
    ))
    .expect("biomes");
    let dir = tempfile::tempdir().unwrap();
    let chest = assets.registry.default_state("minecraft:chest").unwrap().0;
    let item = large_chest();
    let mut chunk = Chunk::empty(20, 20);
    chunk.set(1, 64, 2, chest);
    let mut record = encode(&chunk, assets.registry, &biomes);
    let Tag::Compound(fields) = &mut record.tag else {
        unreachable!()
    };
    let block_entity = Tag::compound([
        ("id", string("minecraft:chest")),
        ("x", Tag::Int(321)),
        ("y", Tag::Int(64)),
        ("z", Tag::Int(322)),
        ("Items", Tag::List(vec![item.clone()])),
    ]);
    fields.insert("block_entities".into(), Tag::List(vec![block_entity]));
    // Written as vanilla writes it: by a `RegionFile`, with no size limit.
    fs::create_dir_all(dir.path().join("region")).unwrap();
    let mut region =
        RegionFile::open_writable(region_path(dir.path(), "region", 0, 0), true).unwrap();
    let position = ChunkPos::new(20, 20);
    let bytes = nbt::write_named(&record, Limits::chunks()).unwrap();
    let stored = ChunkRecord::from_bytes(&bytes, Compression::Zlib, 1).unwrap();
    region.write(position, &stored).unwrap();
    region.sync().unwrap();
    drop(region);
    assert!(dir.path().join("region/c.20.20.mcc").is_file());

    for pass in ["the vanilla record", "Horizon's record"] {
        let save = SaveDir::new(dir.path().to_path_buf(), LevelShape::OVERWORLD);
        let chunk = save
            .load(20, 20, assets.registry, &biomes)
            .unwrap_or_else(|| panic!("{pass} did not load"));
        assert_eq!(chunk.get(1, 64, 2), chest, "{pass}");
        save.save(&[Arc::new(chunk)], assets.registry, &biomes)
            .unwrap_or_else(|e| panic!("{pass} did not save: {e}"));
    }
    let save = SaveDir::new(dir.path().to_path_buf(), LevelShape::OVERWORLD);
    let saved = save.read_record("region", 20, 20).expect("a saved record");
    let Some(Tag::List(entities)) = saved.tag.get("block_entities") else {
        panic!("no block entities");
    };
    let Some(Tag::List(items)) = entities[0].get("Items") else {
        panic!("no items");
    };
    assert_eq!(items.len(), 1);
    assert!(items[0] == item, "the chest's item changed");
}

/// A record the system would not give is not written over; damaged bytes are, as
/// `ChunkMap.handleChunkLoadFailure` makes such a chunk again.
#[cfg(unix)]
#[test]
fn only_a_damaged_record_is_written_over() {
    use std::os::unix::fs::PermissionsExt;
    let Some(root) = std::env::var_os("HORIZON_TEST_RESOURCES").map(PathBuf::from) else {
        return;
    };
    let assets = crate::assets::Assets::load(&root).expect("assets");
    let biomes = Biomes::load(&horizon_assets::resource_source::ResourceRoot::directory(
        root,
    ))
    .expect("biomes");
    let dir = tempfile::tempdir().unwrap();
    let chest = assets.registry.default_state("minecraft:chest").unwrap().0;
    let mut original = Chunk::empty(20, 20);
    original.set(1, 64, 2, chest);
    let folder = dir.path().join("region");
    fs::create_dir_all(&folder).unwrap();
    let external = folder.join("c.20.20.mcc");
    let mut region =
        RegionFile::open_writable(region_path(dir.path(), "region", 0, 0), true).unwrap();
    let mut record = encode(&original, assets.registry, &biomes);
    let Tag::Compound(fields) = &mut record.tag else {
        unreachable!()
    };
    // Incompressible enough to be kept outside the region file.
    let data = large_chest().get("components").unwrap().clone();
    fields.insert("test_data".into(), data);
    let bytes = nbt::write_named(&record, Limits::chunks()).unwrap();
    let stored = ChunkRecord::from_bytes(&bytes, Compression::Zlib, 1).unwrap();
    region.write(ChunkPos::new(20, 20), &stored).unwrap();
    region.sync().unwrap();
    drop(region);
    let written = fs::read(&external).unwrap();

    let replace = |readable_again: bool| {
        let save = SaveDir::new(dir.path().to_path_buf(), LevelShape::OVERWORLD);
        assert!(save.load(20, 20, assets.registry, &biomes).is_none());
        if readable_again {
            // Another reader gets it; the stand-in is still what is loaded.
            fs::set_permissions(&external, fs::Permissions::from_mode(0o644)).unwrap();
            assert!(save.load(20, 20, assets.registry, &biomes).is_some());
        }
        let generated = Arc::new(Chunk::empty(20, 20));
        save.save(&[generated], assets.registry, &biomes).unwrap();
    };
    fs::set_permissions(&external, fs::Permissions::from_mode(0o000)).unwrap();
    // Root reads it all the same.
    if fs::File::open(&external).is_err() {
        replace(true);
        assert!(external.is_file(), "written over");
        fs::set_permissions(&external, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(fs::read(&external).unwrap() == written, "written over");
    }
    fs::set_permissions(&external, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&external, b"not zlib").unwrap();
    replace(false);
    let save = SaveDir::new(dir.path().to_path_buf(), LevelShape::OVERWORLD);
    assert!(save.load(20, 20, assets.registry, &biomes).is_some());
}
