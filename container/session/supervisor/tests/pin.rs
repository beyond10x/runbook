//! The pinned Claude Code version: stated once, in the Dockerfile; the README repeats it.

fn session_file(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// The version of `ARG CLAUDE_CODE_VERSION=<version>` in the Dockerfile, which holds that one assignment.
pub fn pinned_claude_code() -> String {
    let dockerfile = session_file("Dockerfile");
    let pins: Vec<&str> = dockerfile
        .lines()
        .filter_map(|l| l.trim().strip_prefix("ARG CLAUDE_CODE_VERSION="))
        .collect();
    assert_eq!(
        pins.len(),
        1,
        "the Dockerfile states the pin once: {pins:?}"
    );
    let pin = pins[0].trim().to_owned();
    assert!(
        !pin.is_empty() && pin.chars().all(|c| c.is_ascii_digit() || c == '.'),
        "a version of digits and dots: {pin:?}"
    );
    assert_eq!(
        dockerfile.matches(pin.as_str()).count(),
        1,
        "the version {pin} is written once in the Dockerfile"
    );
    pin
}

#[test]
fn the_readme_names_the_pinned_claude_code_version_of_the_dockerfile() {
    let pin = pinned_claude_code();
    let readme = session_file("README.md");
    let named: Vec<&str> = readme
        .match_indices("@anthropic-ai/claude-code@")
        .map(|(i, m)| {
            let rest = &readme[i + m.len()..];
            &rest[..rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(rest.len())]
        })
        .collect();
    assert!(
        !named.is_empty(),
        "the README names `@anthropic-ai/claude-code@<version>`"
    );
    assert!(
        named.iter().all(|v| *v == pin),
        "the README names {named:?}, the Dockerfile pins {pin}"
    );
}
