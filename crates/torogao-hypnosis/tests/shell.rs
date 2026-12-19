//! S0 shell integration test: the title crate re-exports the
//! core's fixed shell line, unchanged.

use torogao_hypnosis::SHELL_LINE;

#[test]
fn title_shell_line_matches_the_core_constant() {
    assert_eq!(
        SHELL_LINE,
        "hypnosis-smoke: shell=true stage=S0 core=torogao-hypnosis-core"
    );
    assert_eq!(SHELL_LINE, torogao_hypnosis::core::SHELL_LINE);
}
