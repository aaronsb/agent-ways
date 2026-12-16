// SPDX-FileCopyrightText: 2025-2026 Aaron Bockelie
// SPDX-License-Identifier: AGPL-3.0-or-later
// From agent-ways: https://github.com/aaronsb/agent-ways

//! One definition of the ways roots (#797), the engine side.
//!
//! The introspection corpus, which resolves a fired way to its criteria,
//! reads the shipped ways from the app copy. A gen1 projection at
//! `~/.claude/hooks/ways` that links to another tree is ignored. One test in
//! this binary, so setting the environment races nothing.
//!
//! References:
//! - ADR-519 item 1: agent-ways keeps nothing of its own in `~/.claude`.

#![cfg(unix)]

use std::path::Path;

fn way(root: &Path, id: &str) {
    let leaf = id.rsplit('/').next().unwrap();
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{leaf}.md")), format!("---\ndescription: the {leaf} way\npattern: {leaf}\n---\n# {leaf}\n")).unwrap();
}

#[test]
fn introspection_reads_the_app_copy() {
    let base = std::env::temp_dir().join(format!("ways-core-one-roots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let home = base.join("home");
    let app = home.join(".local/share/agent-ways/hooks/ways");
    let gen1 = home.join("gen1/hooks/ways");
    way(&app, "dev/newway");
    way(&gen1, "stale/oldway");
    std::fs::create_dir_all(home.join(".claude/hooks")).unwrap();
    std::os::unix::fs::symlink(&gen1, home.join(".claude/hooks/ways")).unwrap();

    std::env::set_var("HOME", &home);
    std::env::set_var("XDG_DATA_HOME", home.join(".local/share"));
    std::env::set_var("XDG_CONFIG_HOME", home.join("config"));

    let project = base.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    for map in [
        ways_core::introspection::default_criteria_map(),
        ways_core::introspection::project_criteria_map(project.to_str().unwrap()),
    ] {
        assert!(map.contains_key("dev/newway"), "app way missing: {:?}", map.keys().collect::<Vec<_>>());
        assert!(!map.contains_key("stale/oldway"), "gen1 projection leaked: {:?}", map.keys().collect::<Vec<_>>());
    }
    let _ = std::fs::remove_dir_all(&base);
}
