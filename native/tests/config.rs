use mascots_core::config::{Config, MascotConfig, Stacking};

fn temp(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("mascots-cfg-{}-{}", std::process::id(), name))
}

#[test]
fn round_trips_through_a_file() {
    let mut cfg = Config::default();
    cfg.settings.audio_device = Some("SteelSeries Sonar - Media".into());
    cfg.settings.global_speed = 1.5;
    let id = cfg.add_mascot("C:\\gifs\\umbreon.gif");
    cfg.mascots[0].flip = true;
    let path = temp("roundtrip.json");
    cfg.save_to(&path).unwrap();
    let loaded = Config::load_from(&path);
    assert_eq!(loaded, cfg);
    assert_eq!(loaded.mascots[0].id, id);
    std::fs::remove_file(path).ok();
}

#[test]
fn missing_or_damaged_files_give_defaults() {
    assert_eq!(Config::load_from(&temp("nope.json")), Config::default());
    let path = temp("junk.json");
    std::fs::write(&path, "{ this is not json").unwrap();
    assert_eq!(Config::load_from(&path), Config::default());
    std::fs::remove_file(path).ok();
}

#[test]
fn unknown_and_missing_fields_are_tolerated() {
    let path = temp("partial.json");
    std::fs::write(&path, r#"{"settings":{"manual_bpm":99,"surprise":true},"mascots":[{"path":"a.gif","extra":1}]}"#).unwrap();
    let cfg = Config::load_from(&path);
    assert_eq!(cfg.settings.manual_bpm, 99.0);
    assert!(cfg.settings.auto_tempo, "missing field gets its default");
    assert_eq!(cfg.mascots.len(), 1);
    assert!(cfg.mascots[0].id != 0, "ids are assigned");
    std::fs::remove_file(path).ok();
}

#[test]
fn values_are_clamped_and_bad_entries_dropped() {
    let mut cfg = Config::default();
    cfg.settings.manual_bpm = 9000.0;
    cfg.settings.global_speed = f64::NAN;
    cfg.settings.correction = 3.0;
    cfg.mascots = vec![
        MascotConfig { id: 5, path: "a.gif".into(), speed: -2.0, base_bpm: 1.0, width: 3, ..Default::default() },
        MascotConfig { id: 5, path: "b.gif".into(), ..Default::default() }, // duplicate id
        MascotConfig { id: 6, path: String::new(), ..Default::default() }, // no path: dropped
    ];
    cfg.sanitize();
    assert_eq!(cfg.settings.manual_bpm, 300.0);
    assert_eq!(cfg.settings.global_speed, 1.0);
    assert_eq!(cfg.settings.correction, 1.0);
    assert_eq!(cfg.mascots.len(), 2);
    assert_eq!(cfg.mascots[0].speed, 0.1);
    assert_eq!(cfg.mascots[0].base_bpm, 30.0);
    assert_eq!(cfg.mascots[0].width, 40);
    assert_ne!(cfg.mascots[0].id, cfg.mascots[1].id, "duplicate ids are fixed");
}

#[test]
fn adding_the_same_gif_twice_reuses_the_entry() {
    let mut cfg = Config::default();
    let a = cfg.add_mascot("C:\\g\\x.gif");
    cfg.mascots[0].enabled = false;
    let b = cfg.add_mascot("c:\\g\\X.GIF");
    assert_eq!(a, b);
    assert_eq!(cfg.mascots.len(), 1);
    assert!(cfg.mascots[0].enabled);
}

#[test]
fn names_come_from_the_file_name() {
    let m = MascotConfig { path: "C:\\stuff\\Dancing Fox.gif".into(), ..Default::default() };
    assert_eq!(m.name(), "Dancing Fox");
}

#[test]
fn stacking_is_saved_and_unknown_values_fall_back() {
    let mut cfg = Config::default();
    cfg.settings.stacking = Stacking::Behind;
    let path = temp("stacking.json");
    cfg.save_to(&path).unwrap();
    assert_eq!(Config::load_from(&path).settings.stacking, Stacking::Behind);
    // a value this version doesn't know makes the whole file unreadable -> defaults (safe)
    std::fs::write(&path, r#"{"settings":{"stacking":"sideways"}}"#).unwrap();
    assert_eq!(Config::load_from(&path).settings.stacking, Stacking::Above);
    for s in Stacking::ALL {
        assert_eq!(Stacking::from_index(s.index()), s);
    }
    std::fs::remove_file(path).ok();
}

#[test]
fn a_mascot_can_have_its_own_layer() {
    let mut cfg = Config::default();
    cfg.settings.stacking = Stacking::Above;
    cfg.add_mascot("a.gif");
    cfg.add_mascot("b.gif");
    cfg.mascots[1].stacking = Some(Stacking::Behind);
    assert_eq!(cfg.mascots[0].layer(cfg.settings.stacking), Stacking::Above, "follows the global setting");
    assert_eq!(cfg.mascots[1].layer(cfg.settings.stacking), Stacking::Behind, "uses its own");
    let path = temp("layer.json");
    cfg.save_to(&path).unwrap();
    let loaded = Config::load_from(&path);
    assert_eq!(loaded.mascots[1].stacking, Some(Stacking::Behind));
    assert_eq!(loaded.mascots[0].stacking, None);
    std::fs::remove_file(path).ok();
}
