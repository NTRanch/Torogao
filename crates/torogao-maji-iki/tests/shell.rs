//! S0 shell integration test: the title crate re-exports the
//! core's fixed shell line, unchanged.

use torogao_maji_iki::SHELL_LINE;

#[test]
fn title_shell_line_matches_the_core_constant() {
    assert_eq!(
        SHELL_LINE,
        "maji-iki-smoke: shell=true stage=S0 core=torogao-maji-iki-core"
    );
    assert_eq!(SHELL_LINE, torogao_maji_iki::core::SHELL_LINE);
}
