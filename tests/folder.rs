use std::path::{Path, PathBuf};
use std::time::Duration;

use stream_agents::{Folder, types};

fn write(root: &Path, name: &str, content: impl AsRef<[u8]>) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn directory(name: &str) -> (tempfile::TempDir, PathBuf) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join(name);
    std::fs::create_dir_all(&root).unwrap();
    (temporary, root)
}

#[test]
fn a_directory_is_read_as_instructions_skills_and_knowledge() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(&root, "instructions.md", "You are Jean.\n");
    write(
        &root,
        "skills/think.md",
        "---\ndescription: Work something out before answering\ndeadline: 30s\n---\nTake your time and reason it through.\n",
    );
    write(
        &root,
        "knowledge/pricing.md",
        "# Pricing\n\nA call costs a penny.\n",
    );

    let folder = Folder::load(&root).unwrap();

    assert_eq!(folder.name, "jean");
    assert_eq!(folder.instructions, "You are Jean.");
    assert_eq!(folder.skills.len(), 1);
    let skill = &folder.skills[0];
    assert_eq!(
        (skill.name.as_str(), skill.description.as_str()),
        ("think", "Work something out before answering")
    );
    assert_eq!(skill.deadline, Duration::from_secs(30));
    assert_eq!(skill.instructions, "Take your time and reason it through.");
    assert_eq!(folder.knowledge.len(), 1);
    assert_eq!(folder.knowledge[0].source, "pricing.md");
    assert_eq!(folder.knowledge_namespace(), "jean");
}

#[test]
fn a_directory_with_only_instructions_is_an_agent() {
    let (_temporary, root) = directory("quiet");
    write(&root, "agent.yaml", "");
    write(&root, "instructions.md", "Say little.\n");

    let folder = Folder::load(&root).unwrap();

    assert!(folder.skills.is_empty() && folder.knowledge.is_empty());
    assert_eq!(folder.knowledge_namespace(), "");
    assert_eq!(folder.name, "quiet");
}

#[test]
fn nested_knowledge_keeps_the_path_it_was_found_at() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "knowledge/reference/api.md",
        "# API\n\nthe endpoints\n",
    );
    write(&root, "knowledge/logo.png", "not a document");
    write(&root, "knowledge/empty.md", "   \n");

    let folder = Folder::load(&root).unwrap();

    assert_eq!(folder.knowledge.len(), 1);
    assert_eq!(folder.knowledge[0].source, "reference/api.md");
}

#[test]
fn declared_pages_are_read_without_being_ingested() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "knowledge/pricing.md",
        "# Pricing\n\nA call costs a penny.\n",
    );
    write(
        &root,
        "knowledge/urls.yaml",
        "- https://example.com/pricing\n- url: https://example.com/plans\n  title: Plans\n  description: What each plan includes.\n",
    );
    write(
        &root,
        "knowledge/reference/urls.yaml",
        "the urls we used to have\n",
    );

    let folder = Folder::load(&root).unwrap();

    let sources: Vec<_> = folder
        .knowledge
        .iter()
        .map(|document| document.source.as_str())
        .collect();
    assert_eq!(sources, ["pricing.md", "reference/urls.yaml"]);
    assert_eq!(folder.knowledge_urls.len(), 2);
    let (bare, described) = (&folder.knowledge_urls[0], &folder.knowledge_urls[1]);
    assert_eq!(
        (
            bare.url.as_str(),
            bare.title.as_str(),
            bare.description.as_str()
        ),
        ("https://example.com/pricing", "", "")
    );
    assert_eq!(
        (
            described.url.as_str(),
            described.title.as_str(),
            described.description.as_str()
        ),
        (
            "https://example.com/plans",
            "Plans",
            "What each plan includes."
        )
    );
}

#[test]
fn a_directory_with_only_pages_has_somewhere_to_look_things_up_in() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "knowledge/urls.yaml",
        "- https://example.com/pricing\n",
    );

    let folder = Folder::load(&root).unwrap();

    assert!(folder.knowledge.is_empty());
    assert_eq!(folder.knowledge_namespace(), "jean");
}

#[test]
fn a_page_that_cannot_be_fetched_or_described_is_refused() {
    for declaration in [
        "- example.com/pricing\n",
        "- url: https://example.com/plans\n  heading: Plans\n",
        "- [https://example.com/plans]\n",
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "knowledge/urls.yaml", declaration);

        assert!(Folder::load(&root).is_err(), "accepted {declaration:?}");
    }
}

#[test]
fn a_skill_without_a_description_is_refused() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "skills/think.md",
        "Just a body, with nothing saying when to use it.\n",
    );

    assert!(Folder::load(&root).is_err());
}

#[test]
fn a_skill_can_be_named_something_other_than_its_file() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "skills/01-think.md",
        "---\nname: think\ndescription: Work something out\ncapture_video: true\n---\nReason it through.\n",
    );

    let folder = Folder::load(&root).unwrap();

    assert_eq!(folder.skills[0].name, "think");
    assert!(folder.skills[0].capture_video);
}

#[test]
fn a_skill_folder_brings_the_files_nested_in_it() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "skills/pdf/SKILL.md",
        "---\ndescription: Fill PDF forms\n---\nFill the form.\n",
    );
    write(&root, "skills/pdf/reference/forms.md", "# Forms\n");
    write(&root, "skills/pdf/scripts/lib/fill.py", "print('filled')\n");
    write(&root, "skills/plain.md", "---\ndescription: d\n---\nbody\n");

    let folder = Folder::load(&root).unwrap();

    let pdf = &folder.skills[0];
    assert_eq!(
        (pdf.name.as_str(), pdf.instructions.as_str()),
        ("pdf", "Fill the form.")
    );
    let files: Vec<_> = pdf
        .files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("reference/forms.md", "# Forms\n"),
            ("scripts/lib/fill.py", "print('filled')\n")
        ]
    );
    assert!(folder.skills[1].files.is_empty());
}

#[test]
fn hidden_files_and_pycache_are_left_out_of_a_skill_folder() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "skills/pdf/SKILL.md",
        "---\ndescription: Fill PDF forms\n---\nFill the form.\n",
    );
    write(&root, "skills/pdf/fill.py", "print('filled')\n");
    write(&root, "skills/pdf/.DS_Store", [0x00, 0xff]);
    write(&root, "skills/pdf/.hidden/notes.md", "secret\n");
    write(
        &root,
        "skills/pdf/__pycache__/fill.cpython-313.pyc",
        [0xcb, 0x0d, 0xff],
    );

    let folder = Folder::load(&root).unwrap();

    let paths: Vec<_> = folder.skills[0].files.keys().map(String::as_str).collect();
    assert_eq!(paths, ["fill.py"]);
}

#[test]
fn a_skill_folder_without_skill_md_is_refused() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(&root, "skills/pdf/fill.py", "print('filled')\n");

    let error = Folder::load(&root).unwrap_err().to_string();

    assert!(
        error.ends_with("has no SKILL.md, so it is not a skill"),
        "{error}"
    );
}

#[test]
fn a_skill_that_is_both_a_file_and_a_folder_is_refused() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(&root, "skills/pdf.md", "---\ndescription: d\n---\nbody\n");
    write(
        &root,
        "skills/pdf/SKILL.md",
        "---\ndescription: d\n---\nbody\n",
    );

    let error = Folder::load(&root).unwrap_err().to_string();

    assert!(
        error.ends_with("skill \"pdf\" is both pdf and pdf.md"),
        "{error}"
    );
}

#[test]
fn a_skill_folder_brings_only_text() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(
        &root,
        "skills/pdf/SKILL.md",
        "---\ndescription: d\n---\nbody\n",
    );
    write(&root, "skills/pdf/logo.png", [0x89, 0x50, 0xff]);

    let error = Folder::load(&root).unwrap_err().to_string();

    assert!(
        error.ends_with("not text, and a skill brings only text files"),
        "{error}"
    );
}

#[test]
fn moving_a_skill_into_a_folder_keeps_its_hash_until_it_brings_a_file() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    let skill = "---\ndescription: Fill PDF forms\ndeadline: 2m\n---\nFill the form.\n";
    write(&root, "skills/pdf.md", skill);
    let single = Folder::load(&root).unwrap().hash();

    std::fs::remove_file(root.join("skills/pdf.md")).unwrap();
    write(&root, "skills/pdf/SKILL.md", skill);
    let moved = Folder::load(&root).unwrap().hash();
    write(&root, "skills/pdf/reference/forms.md", "# Forms\n");
    let with_file = Folder::load(&root).unwrap().hash();

    assert_eq!(moved, single);
    assert_ne!(with_file, moved);
}

#[test]
fn a_deadline_is_a_go_duration_or_seconds() {
    for (written, wanted) in [
        ("1m30s", 90_000),
        ("250ms", 250),
        ("1.5", 1_500),
        ("2h", 7_200_000),
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "");
        write(
            &root,
            "skills/think.md",
            format!("---\ndescription: d\ndeadline: {written}\n---\nbody\n"),
        );

        let folder = Folder::load(&root).unwrap();

        assert_eq!(folder.skills[0].deadline.as_millis(), wanted, "{written}");
    }
}

#[test]
fn a_directory_without_a_declaration_is_not_an_agent() {
    let (_temporary, root) = directory("jean");
    write(&root, "instructions.md", "You are Jean.\n");

    assert!(Folder::load(&root).is_err());
}

#[test]
fn the_declaration_says_what_the_agent_is_called_and_runs_on() {
    let (_temporary, root) = directory("jean");
    write(
        &root,
        "agent.yaml",
        "name: receptionist\nllm: openai/gpt-5.6\nsubagent: openai/gpt-5.6-sol\nsts: \"\"\nkeyterms: [Stream Agents]\nmode: voice\nsandbox: daytona\ngreeting:\n  text: Hello.\n  mode: variation\nvideo:\n  source: camera\n",
    );

    let folder = Folder::load(&root).unwrap();

    assert_eq!(folder.name, "receptionist");
    let settings = &folder.settings;
    assert_eq!(settings.llm, "openai/gpt-5.6");
    assert_eq!(settings.subagent, "openai/gpt-5.6-sol");
    assert_eq!(
        settings.greeting,
        Some(types::Greeting {
            text: "Hello.".into(),
            mode: Some(types::GreetingMode::Variation),
        })
    );
    assert_eq!(settings.keyterms, ["Stream Agents"]);
    assert_eq!(settings.sts.as_deref(), Some(""));
    assert_eq!(settings.mode, Some(types::AgentMode::Voice));
    assert_eq!(settings.sandbox, Some(types::Sandbox::Daytona));
    let video = settings.video.as_ref().unwrap();
    assert_eq!((video.source.as_str(), video.max_frames), ("camera", 1));
}

#[test]
fn saying_nothing_about_speech_to_speech_is_not_turning_it_off() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");

    assert_eq!(Folder::load(&root).unwrap().settings.sts, None);
}

#[test]
fn a_declaration_key_nobody_knows_is_refused() {
    for declaration in [
        "name: jean\nlmm: openai/gpt-5.6\n",
        "agent_plugins: [sentry]\n",
        "video:\n  max_frames: 9\n",
        "keyterms: Stream Agents\n",
        "video:\n  frames: 2\n",
        "sandbox: docker\n",
        "dispatch:\n  sms: enabled\n",
        "dispatch:\n  text: on\n",
        "sandbox_options:\n  memory: 4\n",
        "sandbox_options:\n  timeout: 2h\n",
        "sandbox_options:\n  cpu: two\n",
        "sandbox_options:\n  network: maybe\n",
        "end_of_turn:\n  max_wait_ms: 900\n",
        "end_of_turn: {}\n",
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", declaration);

        assert!(Folder::load(&root).is_err(), "accepted {declaration:?}");
    }
}

/// floor_control is read as written, {} included; which models there are, and whether a wait
/// names one, is the router's to say.
#[test]
fn the_floor_control_is_read_as_written() {
    let chosen = |model: Option<&str>, max_wait_ms: Option<i64>| {
        Some(types::FloorControl {
            model: model.map(str::to_owned),
            max_wait_ms,
        })
    };
    for (declaration, want) in [
        (
            "floor_control:\n  model: stream/chorus-asr\n  max_wait_ms: 800\n",
            chosen(Some("stream/chorus-asr"), Some(800)),
        ),
        (
            "floor_control: {model: stream/chorus-asr}\n",
            chosen(Some("stream/chorus-asr"), None),
        ),
        (
            "floor_control:\n  model: stream/chorus-asr\n  max_wait_ms: ~\n",
            chosen(Some("stream/chorus-asr"), None),
        ),
        (
            "floor_control: {max_wait_ms: 800}\n",
            chosen(None, Some(800)),
        ),
        ("floor_control: {}\n", chosen(None, None)),
        ("floor_control:\n", None),
        ("floor_control: ~\n", None),
        ("llm: openai/gpt-5.6\n", None),
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", declaration);

        let folder = Folder::load(&root).unwrap_or_else(|error| panic!("{declaration:?}: {error}"));

        assert_eq!(folder.settings.floor_control, want, "{declaration:?}");
    }
}

#[test]
fn a_floor_control_that_cannot_be_read_is_refused_naming_why() {
    let mapping = "floor_control is a mapping of model and, optionally, max_wait_ms";
    for (declaration, reason) in [
        ("floor_control: stream/chorus-asr\n", mapping),
        ("floor_control: [stream/chorus-asr]\n", mapping),
        ("floor_control: true\n", mapping),
        ("floor_control: 1\n", mapping),
        (
            "floor_control:\n  model: stream/chorus-asr\n  mode: act\n",
            "\"mode\" is not a floor_control setting; model and max_wait_ms are",
        ),
        (
            "floor_control:\n  model: 1\n",
            "floor_control.model must be a string",
        ),
        (
            "floor_control:\n  model: stream/chorus-asr\n  max_wait_ms: soon\n",
            "floor_control.max_wait_ms must be an integer",
        ),
        (
            "floor_control:\n  model: stream/chorus-asr\n  max_wait_ms: 800.5\n",
            "floor_control.max_wait_ms must be an integer",
        ),
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", declaration);

        let error = Folder::load(&root).unwrap_err().to_string();

        assert!(
            error.contains(reason),
            "{declaration:?} was refused as {error:?}"
        );
    }
}

/// end_of_turn is gone: its one knob is floor_control's max_wait_ms.
#[test]
fn an_end_of_turn_is_refused_by_name() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "end_of_turn:\n  max_wait_ms: 900\n");

    let error = Folder::load(&root).unwrap_err().to_string();

    assert!(
        error.contains("\"end_of_turn\" is not a setting agent.yaml knows"),
        "refused as {error:?}"
    );
}

#[test]
fn plugins_and_plugin_events_are_refused_unless_they_declare_nothing() {
    let wording = |key: &str| {
        format!(
            "{key} is no longer read: plugins were replaced by connectors, so name the provider under connectors"
        )
    };
    for (declaration, key) in [
        ("plugins: [github]\n", "plugins"),
        ("plugins: github\n", "plugins"),
        ("plugins:\n  github: {}\n", "plugins"),
        ("plugins: [github]\nconnectors: [github]\n", "plugins"),
        (
            "plugin_events: [{plugin: github, event: push}]\n",
            "plugin_events",
        ),
        ("plugin_events: push\n", "plugin_events"),
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", format!("name: jean\n{declaration}"));

        let error = Folder::load(&root).unwrap_err().to_string();

        assert!(
            error.contains(&wording(key)) && error.contains("agent.yaml"),
            "{declaration:?} was refused as {error:?}"
        );
    }
    for declaration in [
        "plugins: []\n",
        "plugins:\n",
        "plugins: ~\n",
        "plugin_events: []\n",
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", format!("name: jean\n{declaration}"));

        let folder = Folder::load(&root).unwrap();

        assert_eq!(folder.name, "jean", "{declaration:?}");
    }
}

#[test]
fn a_directory_hashes_the_way_the_python_and_go_sdks_hash_it() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\nllm: openai/gpt-5.6\n");
    write(&root, "instructions.md", "You are Jean.\n");
    write(
        &root,
        "skills/think.md",
        "---\ndescription: Work it out\ndeadline: 30s\n---\nReason it through.\n",
    );
    write(&root, "knowledge/pricing.md", "# Pricing\n\nA penny.\n");

    let folder = Folder::load(&root).unwrap();
    assert_eq!(folder.hash(), "02a7b2c8428f31e3a2b93ca2f5a6ec70");

    write(
        &root,
        "knowledge/urls.yaml",
        "- https://example.com/plans\n",
    );
    assert_ne!(Folder::load(&root).unwrap().hash(), folder.hash());
}

#[test]
fn skill_folders_hash_the_way_the_python_and_go_sdks_hash_them() {
    let (_temporary, root) = directory("jean");
    write(
        &root,
        "agent.yaml",
        "name: jean\nllm: openai/gpt-5.6\nsandbox: daytona\n",
    );
    write(&root, "instructions.md", "You are Jean.\n");
    write(
        &root,
        "skills/think.md",
        "---\ndescription: Work it out\ndeadline: 30s\n---\nReason it through.\n",
    );
    write(
        &root,
        "skills/pdf/SKILL.md",
        "---\ndescription: Fill PDF forms\ndeadline: 2m\n---\nFill the form.\n",
    );
    write(&root, "skills/pdf/reference/forms.md", "# Forms\n");
    write(&root, "skills/pdf/scripts/fill.py", "print('filled')\n");
    write(
        &root,
        "skills/pdf/scripts/lib/fill_lib.py",
        "def fill():\n    return 1\n",
    );
    write(
        &root,
        "skills/pdf/scripts/__pycache__/fill.cpython-313.pyc",
        [0xcb, 0x0d, 0xff],
    );
    write(&root, "skills/pdf/.DS_Store", [0x00, 0xff]);
    write(&root, "knowledge/pricing.md", "# Pricing\n\nA penny.\n");

    assert_eq!(
        Folder::load(&root).unwrap().hash(),
        "e47f7807b97bbcbdee683c6c481d1d36"
    );
}

#[test]
fn schedules_and_simulations_hash_the_way_the_go_sdk_hashes_them() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\nllm: openai/gpt-5.6\n");
    write(&root, "instructions.md", "You are Jean.\n");
    write(
        &root,
        "skills/think.md",
        "---\ndescription: Work it out\ndeadline: 30s\n---\nReason it through.\n",
    );
    write(&root, "knowledge/pricing.md", "# Pricing\n\nA penny.\n");
    write(
        &root,
        "knowledge/urls.yaml",
        "- url: https://example.com/plans\n  refresh_hours: 24\n",
    );
    write(
        &root,
        "simulations/a.yaml",
        "- name: lunch <& more>\n  scenario: Order a club.\n  assertion: One club.\n  variations: 3\n  tags: {team: support}\n- name: dinner\n  scenario: Order soup.\n  assertion: Soup.\n  mode: audio\n",
    );

    let folder = Folder::load(&root).unwrap();

    assert_eq!(folder.knowledge_urls[0].refresh_hours, 24);
    let simulations = folder.simulations.as_ref().unwrap();
    assert_eq!(simulations.len(), 2);
    assert_eq!(simulations[1].mode, "audio");
    assert_eq!(folder.hash(), "cd4143470d394f065b6f39a0026a817c");
}

#[test]
fn an_empty_simulations_directory_is_not_the_same_as_none() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    let without = Folder::load(&root).unwrap();
    std::fs::create_dir(root.join("simulations")).unwrap();
    let empty = Folder::load(&root).unwrap();

    assert_eq!(without.simulations, None);
    assert_eq!(empty.simulations, Some(vec![]));
    assert_ne!(without.hash(), empty.hash());
}

#[test]
fn a_simulation_that_is_misspelt_unfinished_or_named_twice_is_refused() {
    for (file, declaration) in [
        (
            "a.yaml",
            "- name: lunch\n  scenario: s\n  assertion: a\n  judge: x\n",
        ),
        ("a.yaml", "- name: lunch\n  scenario: s\n"),
        (
            "a.yaml",
            "- name: lunch\n  scenario: s\n  assertion: a\n  mode: video\n",
        ),
        ("b.yml", "- name: first\n  scenario: s\n  assertion: a\n"),
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(
            &root,
            "simulations/a.yaml",
            "- name: first\n  scenario: s\n  assertion: a\n",
        );
        write(&root, &format!("simulations/{file}"), declaration);

        assert!(Folder::load(&root).is_err(), "accepted {declaration:?}");
    }
}

#[test]
fn a_page_is_read_again_at_least_an_hour_apart() {
    for declaration in [
        "- url: https://example.com/plans\n  refresh_hours: 0\n",
        "- url: https://example.com/plans\n  refresh_hours: 1.5\n",
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "knowledge/urls.yaml", declaration);

        assert!(Folder::load(&root).is_err(), "accepted {declaration:?}");
    }
}

#[test]
fn the_declaration_names_a_harness_and_refuses_the_keys_it_no_longer_takes() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\nharness: default\n");

    let settings = Folder::load(&root).unwrap().settings;

    assert_eq!(settings.harness, Some(types::Harness::Default));
    for declaration in [
        "harness: fancy\n",
        "speed: 1.1\n",
        "thinking_llm: openai/gpt-5.6-sol\n",
        "greeting:\n  text: Hello.\n  mode: loud\n",
    ] {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", declaration);
        assert!(Folder::load(&root).is_err(), "accepted {declaration:?}");
    }
}

fn greeting(declaration: &str) -> Option<types::Greeting> {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", format!("name: jean\n{declaration}"));
    Folder::load(&root).unwrap().settings.greeting
}

#[test]
fn a_greeting_as_text_has_mode_variation() {
    assert_eq!(
        greeting("greeting: Hello.\n"),
        Some(types::Greeting {
            text: "Hello.".into(),
            mode: Some(types::GreetingMode::Variation),
        })
    );
}

#[test]
fn an_empty_greeting_has_empty_text() {
    assert_eq!(
        greeting("greeting: \"\"\n"),
        Some(types::Greeting {
            text: String::new(),
            mode: Some(types::GreetingMode::Variation),
        })
    );
}

#[test]
fn a_greeting_without_mode_has_mode_variation() {
    for declaration in [
        "greeting:\n  text: Hello.\n",
        "greeting:\n  text: Hello.\n  mode: \"\"\n",
    ] {
        assert_eq!(
            greeting(declaration),
            Some(types::Greeting {
                text: "Hello.".into(),
                mode: Some(types::GreetingMode::Variation),
            }),
            "{declaration:?}"
        );
    }
}

#[test]
fn a_greeting_with_mode_exact_has_mode_exact() {
    assert_eq!(
        greeting("greeting:\n  text: Hello.\n  mode: exact\n"),
        Some(types::Greeting {
            text: "Hello.".into(),
            mode: Some(types::GreetingMode::Exact),
        })
    );
}

#[test]
fn a_greeting_with_no_value_is_none() {
    assert_eq!(greeting("greeting:\n"), None);
}

#[test]
fn a_greeting_that_is_not_text_or_a_mapping_is_refused() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\ngreeting: [Hello.]\n");

    let refusal = Folder::load(&root).unwrap_err().to_string();

    assert!(
        refusal.contains(
            "greeting must be a string, or a mapping with the keys \"text\" and \"mode\""
        ),
        "{refusal}"
    );
}

#[test]
fn something_that_is_not_a_directory_is_not_an_agent() {
    let temporary = tempfile::tempdir().unwrap();
    write(temporary.path(), "jean.md", "You are Jean.");

    assert!(Folder::load(temporary.path().join("jean.md")).is_err());
}

#[test]
fn an_agent_directory_is_found_from_anywhere_below_the_repository() {
    let temporary = tempfile::tempdir().unwrap();
    let repository = temporary.path();
    write(
        repository,
        "examples/voice_agents/jean/agent.yaml",
        "name: jean\n",
    );
    write(repository, "agents/ada/agent.yaml", "name: ada\n");
    std::fs::create_dir_all(repository.join("deep/down")).unwrap();

    let from = repository.join("deep/down");
    assert_eq!(
        Folder::find("jean", &from),
        Some(repository.join("examples/voice_agents/jean"))
    );
    assert_eq!(
        Folder::find("ada", &from),
        Some(repository.join("agents/ada"))
    );
    assert_eq!(Folder::find("nobody", &from), None);
    let inside = repository.join("examples/voice_agents/jean");
    assert_eq!(Folder::find("jean", &inside), Some(inside.clone()));
}

#[test]
fn a_stamp_records_what_was_synced() {
    let temporary = tempfile::tempdir().unwrap();

    assert_eq!(stream_agents::folder::read_stamp(temporary.path()), "");
    stream_agents::folder::write_stamp(temporary.path(), "abc").unwrap();

    assert_eq!(stream_agents::folder::read_stamp(temporary.path()), "abc");
    let written = std::fs::read_to_string(temporary.path().join(".agent_sync")).unwrap();
    assert!(written.ends_with('\n'));
    let stamp: serde_json::Value = serde_json::from_str(&written).unwrap();
    let synced_at = stamp["synced_at"].as_str().unwrap();
    assert_eq!(
        synced_at.len(),
        "2026-09-24T10:00:00+00:00".len(),
        "{synced_at}"
    );
}

fn connectors(declaration: &str) -> Result<Vec<stream_agents::folder::ConnectorSettings>, String> {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", declaration);
    Folder::load(&root)
        .map(|folder| {
            folder
                .settings
                .connectors
                .expect("connectors were declared")
        })
        .map_err(|error| error.to_string())
}

#[test]
fn a_connector_is_the_alias_alone_or_a_mapping() {
    let declared = connectors(
        "connectors:
  - github
  - name: issues
    connector: linear
    tools: [search, create_*]
    connection: work
    required: true
  - name: slack
    tools:
",
    )
    .unwrap();

    assert_eq!(
        declared,
        vec![
            stream_agents::folder::ConnectorSettings {
                name: "github".into(),
                ..Default::default()
            },
            stream_agents::folder::ConnectorSettings {
                name: "issues".into(),
                connector: "linear".into(),
                tools: Some(vec!["search".into(), "create_*".into()]),
                connection: Some("work".into()),
                required: Some(true),
            },
            stream_agents::folder::ConnectorSettings {
                name: "slack".into(),
                ..Default::default()
            },
        ]
    );
}

#[test]
fn saying_nothing_about_connectors_is_not_listing_none() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    assert_eq!(Folder::load(&root).unwrap().settings.connectors, None);

    write(&root, "agent.yaml", "name: jean\nconnectors:\n");
    assert_eq!(Folder::load(&root).unwrap().settings.connectors, None);

    write(&root, "agent.yaml", "connectors: []\n");
    assert_eq!(
        Folder::load(&root).unwrap().settings.connectors,
        Some(Vec::new())
    );
}

fn tool_groups(declaration: &str) -> Result<Option<Vec<types::ToolGroup>>, String> {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", declaration);
    Folder::load(&root)
        .map(|folder| folder.settings.tools)
        .map_err(|error| error.to_string())
}

/// Every SDK refuses these rows with the same reasons.
#[test]
fn a_tool_group_that_cannot_be_read_is_refused_with_its_reason() {
    for (declaration, reason) in [
        (
            "tools:\n  progressive: true\n",
            "tools is a list of groups, each with a name and its tools, such as - {name: booking, loading: full, tools: [lookup_booking]}; progressive: true is now loading: summary, and output_retention moves onto each group",
        ),
        (
            "tools: {}\n",
            "tools is a list of groups, each with a name and its tools, such as - {name: booking, loading: full, tools: [lookup_booking]}; progressive: true is now loading: summary, and output_retention moves onto each group",
        ),
        ("tools: lookup_order\n", "tools must be a list of groups"),
        (
            "tools:\n  - lookup_order\n",
            "a tool group is a mapping with a name and its tools",
        ),
        (
            "tools:\n  - ~\n",
            "a tool group is a mapping with a name and its tools",
        ),
        (
            "tools:\n  - name: orders\n    tools: [a]\n    foo: 1\n",
            "unknown tool group setting: foo",
        ),
        ("tools:\n  - tools: [a]\n", "a tool group needs a name"),
        (
            "tools:\n  - name: Orders\n    tools: [a]\n",
            "tool group \"Orders\": name is a lowercase letter, then up to 62 lowercase letters, digits, - or _",
        ),
        (
            "tools:\n  - name: 7\n    tools: [a]\n",
            "tool group \"7\": name is a lowercase letter, then up to 62 lowercase letters, digits, - or _",
        ),
        (
            "tools:\n  - name: {a: b}\n    tools: [a]\n",
            "a tool group name is a lowercase letter, then up to 62 lowercase letters, digits, - or _",
        ),
        (
            "tools:\n  - name: orders\n",
            "tool group \"orders\" names no tools",
        ),
        (
            "tools:\n  - name: orders\n    tools: []\n",
            "tool group \"orders\" names no tools",
        ),
        (
            "tools:\n  - name: orders\n    tools: a\n",
            "tool group \"orders\" names no tools",
        ),
        (
            "tools:\n  - name: orders\n    tools: [{a: b}]\n",
            "tool group \"orders\" should name its tools as text",
        ),
        (
            "tools:\n  - name: orders\n    tools: [1]\n",
            "tool group \"orders\" should name its tools as text",
        ),
        (
            "tools:\n  - name: orders\n    tools: [~]\n",
            "tool group \"orders\" should name its tools as text",
        ),
        (
            "tools:\n  - name: orders\n    loading: eager\n    tools: [a]\n",
            "tool group \"orders\": loading is full, summary, deferred, not \"eager\"",
        ),
        (
            "tools:\n  - name: orders\n    output_retention: 30\n    tools: [a]\n",
            "tool group \"orders\": output_retention is none, a number of hours such as 12h, or a number of days such as 30d, not \"30\"",
        ),
        (
            "tools:\n  - name: orders\n    output_retention: 30m\n    tools: [a]\n",
            "tool group \"orders\": output_retention is none, a number of hours such as 12h, or a number of days such as 30d, not \"30m\"",
        ),
        (
            "tools:\n  - name: orders\n    output_retention: 0h\n    tools: [a]\n",
            "tool group \"orders\": output_retention is none, a number of hours such as 12h, or a number of days such as 30d, not \"0h\"",
        ),
        (
            "tools:\n  - name: orders\n    output_retention: [a]\n    tools: [a]\n",
            "tool group \"orders\": output_retention is none, a number of hours such as 12h, or a number of days such as 30d",
        ),
    ] {
        let error = tool_groups(&format!("name: jean\n{declaration}")).unwrap_err();

        assert!(
            error.ends_with(&format!("agent.yaml: {reason}")),
            "{declaration:?} gave the error {error:?}. Expected: {reason:?}"
        );
    }
}

#[test]
fn tool_groups_are_read_and_an_empty_setting_is_left_out() {
    let groups = tool_groups(
        "name: jean\ntools:\n  - name: orders\n    tools: [lookup_order]\n  - name: billing\n    loading: summary\n    output_retention: 30d\n    tools: [refund, invoice]\n  - name: notes\n    loading: ~\n    output_retention: ~\n    tools: [a]\n",
    )
    .unwrap();

    assert_eq!(
        groups,
        Some(vec![
            types::ToolGroup {
                name: "orders".into(),
                tools: vec!["lookup_order".into()],
                ..Default::default()
            },
            types::ToolGroup {
                name: "billing".into(),
                tools: vec!["refund".into(), "invoice".into()],
                loading: Some(types::ToolLoading::Summary),
                output_retention: Some("30d".into()),
                ..Default::default()
            },
            types::ToolGroup {
                name: "notes".into(),
                tools: vec!["a".into()],
                ..Default::default()
            },
        ])
    );
}

/// The router checks the range of output_retention. The SDK checks only its form.
#[test]
fn an_output_retention_of_the_right_form_loads() {
    for retention in ["none", "3651d"] {
        let groups = tool_groups(&format!(
            "name: jean\ntools:\n  - name: orders\n    output_retention: {retention}\n    tools: [a]\n"
        ))
        .unwrap()
        .unwrap();

        assert_eq!(groups[0].output_retention.as_deref(), Some(retention));
    }
}

fn child_agents(declaration: &str) -> Result<Option<Vec<types::ChildAgent>>, String> {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", format!("name: jean\n{declaration}"));
    Folder::load(&root)
        .map(|folder| folder.settings.agents)
        .map_err(|error| error.to_string())
}

#[test]
fn agents_are_read_with_the_keys_the_router_takes_an_empty_list_included() {
    assert_eq!(
        child_agents(
            "agents:\n  - config: billing\n    tool: ask_billing\n    description: Answers questions about invoices.\n    timeout_ms: 60000\n    max_tool_rounds: -1\n  - {config: returns, tool: ask_returns}\n"
        )
        .unwrap(),
        Some(vec![
            types::ChildAgent {
                config: "billing".into(),
                tool: "ask_billing".into(),
                description: Some("Answers questions about invoices.".into()),
                timeout_ms: Some(60_000),
                max_tool_rounds: Some(-1),
            },
            types::ChildAgent {
                config: "returns".into(),
                tool: "ask_returns".into(),
                description: None,
                timeout_ms: None,
                max_tool_rounds: None,
            },
        ])
    );

    assert_eq!(
        child_agents("agents: [{config: billing, tool: ask_billing, max_tool_rounds: 0}]\n")
            .unwrap(),
        Some(vec![types::ChildAgent {
            config: "billing".into(),
            tool: "ask_billing".into(),
            description: None,
            timeout_ms: None,
            max_tool_rounds: Some(0),
        }])
    );

    // Whether a value is in range is the router's to say, so it is sent as written.
    assert_eq!(
        child_agents("agents:\n  - config: billing\n    tool: ask_billing\n    timeout_ms: 0\n")
            .unwrap(),
        Some(vec![types::ChildAgent {
            config: "billing".into(),
            tool: "ask_billing".into(),
            description: None,
            timeout_ms: Some(0),
            max_tool_rounds: None,
        }])
    );

    assert_eq!(
        child_agents(
            "agents:\n  - config: billing\n    tool: ask_billing\n    description:\n    timeout_ms: ~\n    max_tool_rounds: null\n  - {config: returns, tool: ask_returns, description: ''}\n"
        )
        .unwrap(),
        Some(vec![
            types::ChildAgent {
                config: "billing".into(),
                tool: "ask_billing".into(),
                description: None,
                timeout_ms: None,
                max_tool_rounds: None,
            },
            types::ChildAgent {
                config: "returns".into(),
                tool: "ask_returns".into(),
                description: None,
                timeout_ms: None,
                max_tool_rounds: None,
            },
        ])
    );

    assert_eq!(child_agents("agents: []\n").unwrap(), Some(Vec::new()));

    for declaration in [
        "",
        "agents:\nllm: llm-fast\n",
        "agents: null\n",
        "agents: ~\n",
        "agents:\n  # later\n",
    ] {
        assert_eq!(child_agents(declaration).unwrap(), None, "{declaration:?}");
    }
}

#[test]
fn agents_that_cannot_be_read_are_refused_with_their_reason() {
    for (declaration, reason) in [
        ("agents: billing\n", "agents should be a list"),
        ("agents:\n  config: billing\n", "agents should be a list"),
        ("agents: {}\n", "agents should be a list"),
        ("agents: true\n", "agents should be a list"),
        (
            "agents:\n  - billing\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - ~\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - [billing]\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - tool: ask_billing\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - config: billing\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - config: ''\n    tool: ask_billing\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - config: billing\n    tool: ''\n",
            "agents: each one is a mapping with a config and a tool",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    timeout: 60000\n",
            "unknown agents setting: timeout",
        ),
        (
            "agents:\n  - config: 123\n    tool: ask_billing\n",
            "agents.config must be a string",
        ),
        (
            "agents:\n  - config: billing\n    tool: true\n",
            "agents.tool must be a string",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    description: 42\n",
            "agents.description must be a string",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    description: [a]\n",
            "agents.description must be a string",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    timeout_ms: 1m\n",
            "agents.timeout_ms must be an integer",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    timeout_ms: '60000'\n",
            "agents.timeout_ms must be an integer",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    timeout_ms: ''\n",
            "agents.timeout_ms must be an integer",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    timeout_ms: true\n",
            "agents.timeout_ms must be an integer",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    max_tool_rounds: 2.5\n",
            "agents.max_tool_rounds must be an integer",
        ),
        (
            "agents:\n  - config: billing\n    tool: ask_billing\n    max_tool_rounds: four\n",
            "agents.max_tool_rounds must be an integer",
        ),
    ] {
        let error = child_agents(declaration).unwrap_err();

        assert!(
            error.ends_with(&format!("agent.yaml: {reason}")),
            "{declaration:?} gave the error {error:?}. Expected: {reason:?}"
        );
    }
}

const DEFINITIONS_OF: &str =
    "name: jean\ntools:\n  - name: device\n    tools: [get_location]\n    definitions:";
const ITEM: &str = "\n      - ";

/// Every SDK refuses these rows with the same reasons.
#[test]
fn a_tool_definition_that_cannot_be_read_is_refused_with_its_reason() {
    for (definitions, reason) in [
        (
            " get_location".to_string(),
            "tool group \"device\": definitions must be a list, one mapping for each function",
        ),
        (
            " {name: get_location}".to_string(),
            "tool group \"device\": definitions must be a list, one mapping for each function",
        ),
        (
            format!("{ITEM}get_location"),
            "tool group \"device\": a tool definition is a mapping with a name and a description",
        ),
        (
            format!("{ITEM}~"),
            "tool group \"device\": a tool definition is a mapping with a name and a description",
        ),
        (
            format!("{ITEM}{{name: get_location, summary: Where.}}"),
            "unknown tool definition setting: summary",
        ),
        (
            format!("{ITEM}{{name: get_location, zeta: 1, beta: 2}}"),
            "unknown tool definition setting: beta",
        ),
        (
            format!("{ITEM}{{description: Where.}}"),
            "tool group \"device\": a tool definition needs a name",
        ),
        (
            format!("{ITEM}{{name: \"\", description: Where.}}"),
            "tool group \"device\": a tool definition needs a name",
        ),
        (
            format!("{ITEM}{{name: ~, description: Where.}}"),
            "tool group \"device\": a tool definition needs a name",
        ),
        (
            format!("{ITEM}{{name: [a], description: Where.}}"),
            "tool group \"device\": a tool definition needs a name",
        ),
        (
            format!("{ITEM}{{name: get_location, description: [a]}}"),
            "tool definition \"get_location\": description must be text",
        ),
        (
            format!("{ITEM}{{name: get_location, display_title: {{a: b}}}}"),
            "tool definition \"get_location\": display_title must be text",
        ),
        (
            format!("{ITEM}{{name: get_location, parameters: object}}"),
            "tool definition \"get_location\": parameters must be a JSON Schema object, such as {type: object}",
        ),
        (
            format!("{ITEM}{{name: get_location, parameters: [a]}}"),
            "tool definition \"get_location\": parameters must be a JSON Schema object, such as {type: object}",
        ),
        (
            format!("{ITEM}{{name: get_location, approval: Share it}}"),
            "tool definition \"get_location\": approval must be a mapping with a title",
        ),
        (
            format!("{ITEM}{{name: get_location, approval: {{title: Share it, button: Yes}}}}"),
            "unknown approval setting: button",
        ),
        (
            format!("{ITEM}{{name: get_location, approval: {{title: [a]}}}}"),
            "tool definition \"get_location\": approval title must be text",
        ),
    ] {
        let error = tool_groups(&format!("{DEFINITIONS_OF}{definitions}\n")).unwrap_err();

        assert!(
            error.ends_with(&format!("agent.yaml: {reason}")),
            "{definitions:?} gave the error {error:?}. Expected: {reason:?}"
        );
    }
}

#[test]
fn each_approval_text_that_is_not_text_is_refused() {
    for key in ["message", "reason_argument", "allow_title", "decline_title"] {
        for value in ["[a]", "{a: b}"] {
            let error = tool_groups(&format!(
                "{DEFINITIONS_OF}{ITEM}{{name: get_location, approval: {{title: Share?, {key}: {value}}}}}\n"
            ))
            .unwrap_err();

            let reason = format!("tool definition \"get_location\": approval {key} must be text");
            assert!(
                error.ends_with(&format!("agent.yaml: {reason}")),
                "{key}: {value} gave the error {error:?}. Expected: {reason:?}"
            );
        }
    }
}

#[test]
fn an_empty_definitions_list_is_left_out() {
    for definitions in [" []", " ~", "", " \"\""] {
        let groups = tool_groups(&format!("{DEFINITIONS_OF}{definitions}\n"))
            .unwrap()
            .unwrap();

        assert_eq!(groups[0].definitions, None, "{definitions:?}");
    }
}

#[test]
fn tool_definition_texts_are_read_as_written() {
    let groups = tool_groups(&format!(
        "{DEFINITIONS_OF}{ITEM}name: get_location\n        description: Where the person is.\n        display_title: Checking your location\n        approval: {{title: Share your location?, message: Only your city., reason_argument: purpose, allow_title: Share, decline_title: Not now}}{ITEM}{{name: 7, description: 42}}\n"
    ))
    .unwrap()
    .unwrap();

    assert_eq!(
        groups[0].definitions,
        Some(vec![
            types::ToolDefinition {
                name: "get_location".into(),
                description: "Where the person is.".into(),
                display_title: Some("Checking your location".into()),
                approval: Some(types::SessionToolApproval {
                    title: "Share your location?".into(),
                    message: Some("Only your city.".into()),
                    reason_argument: Some("purpose".into()),
                    allow_title: Some("Share".into()),
                    decline_title: Some("Not now".into()),
                }),
                ..Default::default()
            },
            types::ToolDefinition {
                name: "7".into(),
                description: "42".into(),
                ..Default::default()
            },
        ])
    );
}

#[test]
fn a_tool_definition_setting_with_no_value_is_left_out() {
    let groups = tool_groups(&format!(
        "{DEFINITIONS_OF}{ITEM}name: get_location\n        description: \"\"\n        display_title: ~\n        parameters:\n        approval:{ITEM}{{name: list_events, parameters: \"\", approval: \"\"}}{ITEM}{{name: find_place, approval: {{}}}}\n"
    ))
    .unwrap()
    .unwrap();

    assert_eq!(
        groups[0].definitions,
        Some(vec![
            types::ToolDefinition {
                name: "get_location".into(),
                ..Default::default()
            },
            types::ToolDefinition {
                name: "list_events".into(),
                ..Default::default()
            },
            types::ToolDefinition {
                name: "find_place".into(),
                approval: Some(types::SessionToolApproval::default()),
                ..Default::default()
            },
        ])
    );
}

#[test]
fn parameters_have_their_yaml_types() {
    let groups = tool_groups(&format!(
        "{DEFINITIONS_OF}{ITEM}name: get_location\n        parameters:\n          n: ~\n          e:\n          b1: true\n          b2: FALSE\n          i: 42\n          neg: -3\n          o: 0o17\n          h: 0x1F\n          f: 1.5\n          x: 1e3\n          d: .5\n          s1: \"7\"\n          s2: !!str true\n          s3: yes\n          s4: on\n          s5: 0xwallet\n          list: [1, a, true]\n          nested: {{k: v}}\n          7: seven\n          inf: .inf\n          big: 99999999999999999999\n"
    ))
    .unwrap()
    .unwrap();

    let definitions = groups[0].definitions.clone().unwrap();
    assert_eq!(
        serde_json::Value::Object(definitions[0].parameters.clone()),
        serde_json::json!({
            "n": null, "e": null, "b1": true, "b2": false, "i": 42, "neg": -3, "o": 15, "h": 31,
            "f": 1.5, "x": 1000.0, "d": 0.5, "s1": "7", "s2": "true", "s3": "yes", "s4": "on",
            "s5": "0xwallet", "list": [1, "a", true], "nested": {"k": "v"}, "7": "seven",
            "inf": ".inf", "big": 1e20,
        })
    );
}

#[test]
fn tool_definitions_that_use_an_alias_load() {
    let groups = tool_groups(&format!(
        "{DEFINITIONS_OF}{ITEM}name: get_location\n        description: &d Where.\n        parameters: &p {{type: object, required: [purpose]}}\n        approval: &a {{title: Share?}}{ITEM}name: list_events\n        description: *d\n        parameters: *p\n        approval: *a\n"
    ))
    .unwrap()
    .unwrap();

    let definitions = groups[0].definitions.clone().unwrap();
    assert_eq!(
        serde_json::to_value(&definitions[1]).unwrap(),
        serde_json::json!({
            "name": "list_events",
            "description": "Where.",
            "parameters": {"type": "object", "required": ["purpose"]},
            "approval": {"title": "Share?"},
        })
    );
}

#[test]
fn a_connector_that_names_nothing_grants_nothing_or_connects_nowhere_is_refused() {
    for (declaration, wording) in [
        ("connectors:\n  -\n", "a connector needs a name"),
        ("connectors:\n  - ''\n", "a connector needs a name"),
        (
            "connectors:\n  - connector: github\n",
            "a connector needs a name",
        ),
        (
            "connectors:\n  - name: github\n    tools: []\n",
            "connector \"github\": tools: [] grants nothing; leave tools out for every tool",
        ),
        (
            "connectors:\n  - name: github\n    connection: ''\n",
            "connector \"github\": connection must be user, or an app connection's id or label",
        ),
        (
            "connectors:\n  - name: github\n    connection:\n      id: c1\n",
            "connector \"github\": connection must be user, or an app connection's id or label",
        ),
        ("connectors: github\n", "connectors must be a list"),
        ("connectors: {}\n", "connectors must be a list"),
        (
            "connectors:\n  - name: github\n    tool: [search]\n",
            "\"tool\" is not a connector setting",
        ),
        (
            "connectors:\n  - name: github\n    tools: {}\n",
            "connectors.tools is a list of strings",
        ),
    ] {
        let error = connectors(declaration).unwrap_err();

        assert!(
            error.contains(wording),
            "{declaration:?} was refused as {error:?}, not {wording:?}"
        );
    }
}

#[test]
fn connectors_are_hashed_as_written() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\nconnectors:\n  - github\n");

    // md5(1) of the declaration, then a newline for each of the two empty parts.
    assert_eq!(
        Folder::load(&root).unwrap().hash(),
        "c6be0c5bb3f7882ba3be686f1c057a14"
    );
}

#[test]
fn hidden_files_are_left_out_of_knowledge() {
    let (_temporary, root) = directory("jean");
    write(&root, "agent.yaml", "name: jean\n");
    write(&root, "knowledge/pricing.md", "A penny.\n");
    write(&root, "knowledge/.draft.md", "Not yet.\n");
    write(&root, "knowledge/.git/notes.md", "Not a document.\n");
    write(&root, "knowledge/__pycache__/notes.md", "Not a document.\n");
    write(&root, "knowledge/guides/setup.md", "Plug it in.\n");
    write(&root, "knowledge/guides/.draft.md", "Not yet.\n");
    write(&root, "knowledge/guides/.git/notes.md", "Not a document.\n");

    let folder = Folder::load(&root).unwrap();

    let sources: Vec<_> = folder
        .knowledge
        .iter()
        .map(|document| document.source.as_str())
        .collect();
    assert_eq!(sources, ["guides/setup.md", "pricing.md"]);
}

/// What an agent directory syncs is what it holds: a link out of it is refused wherever it is.
#[cfg(unix)]
mod links {
    use std::path::{Path, PathBuf};

    use stream_agents::Folder;

    use super::{directory, write};

    const SKILL: &str = "---\ndescription: Work it out\n---\nReason it through.\n";

    /// Files by name and what they say.
    type Files = &'static [(&'static str, &'static str)];

    /// Points `name`, under `root`, at `target`.
    fn link(root: &Path, name: &str, target: impl AsRef<Path>) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, path).unwrap();
    }

    fn refused(root: &Path) -> String {
        let error = Folder::load(root).unwrap_err().to_string();
        assert!(
            error.contains("links outside the agent directory"),
            "{} was refused as {error:?}",
            root.display()
        );
        error
    }

    #[test]
    fn a_file_linked_from_outside_the_agent_directory_is_refused() {
        let cases: [(Files, Files, &str, &str); 15] = [
            (
                &[("agent.yaml", "name: jean\n")],
                &[],
                "agent.yaml",
                "agent.yaml",
            ),
            (
                &[("notes.md", "Elsewhere.\n")],
                &[],
                "instructions.md",
                "notes.md",
            ),
            (
                &[("notes.md", "Elsewhere.\n")],
                &[],
                "guardrail.md",
                "notes.md",
            ),
            (&[("skills/think.md", SKILL)], &[], "skills", "skills"),
            (&[("think.md", SKILL)], &[], "skills/think.md", "think.md"),
            (&[("think/SKILL.md", SKILL)], &[], "skills/think", "think"),
            (
                &[("SKILL.md", SKILL)],
                &[],
                "skills/think/SKILL.md",
                "SKILL.md",
            ),
            (
                &[("notes.txt", "Elsewhere.\n")],
                &[("skills/think/SKILL.md", SKILL)],
                "skills/think/notes.txt",
                "notes.txt",
            ),
            (
                &[("reference/notes.txt", "Elsewhere.\n")],
                &[("skills/think/SKILL.md", SKILL)],
                "skills/think/reference",
                "reference",
            ),
            (
                &[("knowledge/doc.md", "Elsewhere.\n")],
                &[],
                "knowledge",
                "knowledge",
            ),
            (
                &[("doc.md", "Elsewhere.\n")],
                &[],
                "knowledge/doc.md",
                "doc.md",
            ),
            (
                &[("urls.yaml", "- https://example.com/elsewhere\n")],
                &[("knowledge/doc.md", "Here.\n")],
                "knowledge/urls.yaml",
                "urls.yaml",
            ),
            (
                &[("simulations/calls.yaml", "[]\n")],
                &[],
                "simulations",
                "simulations",
            ),
            (
                &[("calls.yaml", "[]\n")],
                &[],
                "simulations/calls.yaml",
                "calls.yaml",
            ),
            (
                &[("loose/doc.md", "Elsewhere.\n")],
                &[("knowledge/doc.md", "Here.\n")],
                "knowledge/loose",
                "loose",
            ),
        ];
        let mut read = Vec::new();
        for (outside, inside, linked, to) in cases {
            let (_elsewhere, elsewhere) = directory("elsewhere");
            for (name, content) in outside {
                write(&elsewhere, name, content);
            }
            let (_temporary, root) = directory("jean");
            if linked != "agent.yaml" {
                write(&root, "agent.yaml", "name: jean\n");
            }
            for (name, content) in inside {
                write(&root, name, content);
            }
            link(&root, linked, elsewhere.join(to));

            match Folder::load(&root) {
                Err(error)
                    if error
                        .to_string()
                        .contains(&format!("{linked}: links outside the agent directory")) => {}
                other => read.push(format!(
                    "{linked}: {:?}",
                    other.map(|_| "loaded").map_err(|error| error.to_string())
                )),
            }
        }
        assert!(read.is_empty(), "{read:#?}");
    }

    #[test]
    fn a_knowledge_directory_linked_one_level_up_is_refused() {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        // Nothing else is up there, so only refusing knowledge/ itself stops a walk reading the
        // agent's own files back through it.
        link(&root, "knowledge", root.parent().unwrap());

        assert!(refused(&root).contains("knowledge: links outside"));
    }

    #[test]
    fn a_link_that_stays_inside_the_agent_directory_is_read() {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "shared/think.md", SKILL);
        write(&root, "shared/pricing.md", "A penny.\n");
        link(
            &root,
            "skills/think.md",
            Path::new("..").join("shared/think.md"),
        );
        link(
            &root,
            "knowledge/pricing.md",
            Path::new("..").join("shared/pricing.md"),
        );
        // The agent directory is itself reached through a link, as a checkout often is.
        let (_through, through) = directory("through");
        link(&through, "linked", &root);

        let folder = Folder::load(through.join("linked")).unwrap();

        let skills: Vec<_> = folder
            .skills
            .iter()
            .map(|skill| skill.instructions.as_str())
            .collect();
        assert_eq!(skills, ["Reason it through."]);
        let knowledge: Vec<_> = folder
            .knowledge
            .iter()
            .map(|document| (document.source.as_str(), document.text.as_str()))
            .collect();
        assert_eq!(knowledge, [("pricing.md", "A penny.\n")]);
    }

    #[test]
    fn an_agent_directory_named_relative_to_the_working_directory_keeps_its_links() {
        let (_temporary, root) = directory("jean");
        let (_elsewhere, elsewhere) = directory("elsewhere");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "shared/think.md", SKILL);
        write(&root, "shared/pricing.md", "A penny.\n");
        write(&elsewhere, "notes.md", "Elsewhere.\n");
        link(&root, "skills/think.md", root.join("shared/think.md"));
        link(
            &root,
            "knowledge/pricing.md",
            Path::new("..").join("shared/pricing.md"),
        );
        // Relative to the working directory, without changing it under the other tests.
        let mut relative = PathBuf::new();
        for _ in std::env::current_dir().unwrap().components().skip(1) {
            relative.push("..");
        }
        relative.push(root.strip_prefix("/").unwrap());

        let folder = Folder::load(&relative).unwrap();
        assert_eq!((folder.skills.len(), folder.knowledge.len()), (1, 1));

        link(&root, "instructions.md", elsewhere.join("notes.md"));
        refused(&relative);
    }

    #[test]
    fn a_name_that_only_shares_a_prefix_is_compared_as_a_whole() {
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "..shared/a.md", "A penny.\n");
        link(
            &root,
            "knowledge/a.md",
            Path::new("..").join("..shared/a.md"),
        );

        let folder = Folder::load(&root).unwrap();
        assert_eq!(folder.knowledge[0].text, "A penny.\n");

        let sibling = root.with_file_name("jean-2");
        write(&sibling, "notes.md", "Elsewhere.\n");
        link(&root, "instructions.md", sibling.join("notes.md"));
        refused(&root);
    }

    #[test]
    fn a_link_to_itself_is_refused() {
        let mut read = Vec::new();
        for linked in [
            "instructions.md",
            "skills/loop.md",
            "knowledge/loop.md",
            "simulations/loop.yaml",
        ] {
            let (_temporary, root) = directory("jean");
            write(&root, "agent.yaml", "name: jean\n");
            link(&root, linked, root.join(linked));

            match Folder::load(&root) {
                Err(error)
                    if error
                        .to_string()
                        .contains(&format!("{linked}: links outside the agent directory")) => {}
                other => read.push(format!(
                    "{linked}: {:?}",
                    other.map(|_| "loaded").map_err(|error| error.to_string())
                )),
            }
        }
        assert!(read.is_empty(), "{read:#?}");
    }

    #[test]
    fn an_editors_lock_file_in_skills_and_simulations_is_left_out() {
        let lunch = "- name: lunch\n  scenario: Order lunch.\n  assertion: Lunch is ordered.\n";
        let (_temporary, root) = directory("jean");
        write(&root, "agent.yaml", "name: jean\n");
        write(&root, "instructions.md", "Be brief.\n");
        write(&root, "skills/think.md", SKILL);
        write(&root, "skills/.draft.md", SKILL);
        write(&root, "knowledge/pricing.md", "A penny.\n");
        write(&root, "simulations/calls.yaml", lunch);
        write(
            &root,
            "simulations/.draft.yaml",
            lunch.replacen("lunch", "draft", 1),
        );
        // What Emacs leaves beside a file with unsaved edits: a link to who is editing it.
        link(&root, "skills/.#think.md", "jean@laptop.4242:1732500000");
        link(
            &root,
            "simulations/.#calls.yaml",
            "jean@laptop.4242:1732500000",
        );

        let folder = Folder::load(&root).unwrap();

        assert_eq!(folder.instructions, "Be brief.");
        let skills: Vec<_> = folder
            .skills
            .iter()
            .map(|skill| skill.name.as_str())
            .collect();
        assert_eq!(skills, ["think"]);
        let knowledge: Vec<_> = folder
            .knowledge
            .iter()
            .map(|document| document.source.as_str())
            .collect();
        assert_eq!(knowledge, ["pricing.md"]);
        let simulations: Vec<_> = folder
            .simulations
            .iter()
            .flatten()
            .map(|simulation| simulation.name.as_str())
            .collect();
        assert_eq!(simulations, ["lunch"]);
    }
}
