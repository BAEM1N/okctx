#[allow(dead_code)]
mod common;
use common::Project;

#[test]
fn both_guides_offer_the_same_exact_fields_offline() {
    let p = Project::new("guide");
    p.put("settings.json", "broken");
    let mut keys = Vec::new();
    for lang in ["en", "ko"] {
        let guide = p.json(&["guide", "--lang", lang, "--json"]);
        assert_eq!(guide["lang"], lang);
        assert_eq!(guide["okf"], "0.3");
        let fields = guide["fields"].as_array().unwrap();
        assert_eq!(fields.len(), 18);
        let mut names = Vec::new();
        for field in fields {
            let name = field["name"].as_str().unwrap();
            assert!(!names.contains(&name.to_owned()));
            assert_eq!(name == "type", field["required"] == "always");
            let one = p.json(&["guide", "--lang", lang, "--field", name, "--json"]);
            assert_eq!(one["fields"].as_array().unwrap().len(), 1);
            assert_eq!(one["fields"][0], *field);
            names.push(name.to_owned());
        }
        keys.push(names);
    }
    assert_eq!(keys[0], keys[1]);
    p.fails(&["guide", "--field", "imaginary"]);
    let r = p.run(&["guide", "--field", "description"]);
    let s = String::from_utf8(r.stdout).unwrap();
    assert!(s.contains("한 문장") && s.lines().count() == 1);
    assert!(!p.path("cache").exists());
}

#[test]
fn instructional_text_stays_short_and_distinguishes_opening_from_searching() {
    let p = Project::new("agent-text");
    for lang in ["ko", "en"] {
        for (topic, markers) in [
            (
                "hook",
                vec!["--focus", "--cite", "--scope project --decision off"],
            ),
            (
                "context",
                vec!["--via prefix", "--via path", "--snippets", "--stream"],
            ),
            (
                "capture",
                vec!["--field description", "lint -", "--apply --expect"],
            ),
            ("evidence", vec!["--if-revision", "--line", "--inspect"]),
            ("setup", vec!["doctor", "connect", "--expect", "--plan"]),
        ] {
            let out = p.run(&["agent", topic, "--lang", lang]);
            assert!(out.status.success());
            let text = String::from_utf8(out.stdout).unwrap();
            if topic == "hook" {
                assert_eq!(text.lines().count(), 2);
            }
            for word in markers {
                assert!(text.contains(word), "{topic} {word}");
            }
        }
    }
}
