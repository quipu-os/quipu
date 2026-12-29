// SPDX-License-Identifier: GPL-3.0-or-later

//! The rule for external code: each external crate has a written reason.

/// Returns the external crates in `lock` that have no reason in `document`.
///
/// `lock` is the text of `Cargo.lock`. `document` is Markdown with one table
/// row for each crate: the name, then the reason.
#[must_use]
pub fn without_reason<'lock>(lock: &'lock str, document: &str) -> Vec<&'lock str> {
    lock.split("[[package]]")
        .filter(|package| field(package, "source").is_some())
        .filter_map(|package| field(package, "name"))
        .filter(|name| !has_reason(document, name))
        .collect()
}

/// Returns the value of `key = "value"` in one package entry of `Cargo.lock`.
fn field<'lock>(package: &'lock str, key: &str) -> Option<&'lock str> {
    package.lines().find_map(|line| {
        let (name, value) = line.split_once(" = ")?;
        (name == key).then(|| value.trim_matches('"'))
    })
}

fn has_reason(document: &str, name: &str) -> bool {
    document.lines().any(|line| {
        let mut cells = line.trim().trim_matches('|').split('|').map(str::trim);
        cells.next().map(|cell| cell.trim_matches('`')) == Some(name)
            && cells.next().is_some_and(|reason| !reason.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::without_reason;

    const LOCK: &str = r#"
version = 4

[[package]]
name = "crc32c"
version = "0.6.8"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "00"

[[package]]
name = "xtask"
version = "0.1.0"
dependencies = [
 "crc32c",
]
"#;

    #[test]
    fn external_crate_without_a_row_is_reported() {
        assert_eq!(without_reason(LOCK, "No external crates."), ["crc32c"]);
    }

    #[test]
    fn external_crate_with_a_reason_is_accepted() {
        let document = "| Crate | Reason |\n| --- | --- |\n| `crc32c` | Checksum of a block |";
        assert_eq!(without_reason(LOCK, document), [""; 0]);
    }

    #[test]
    fn empty_reason_is_reported() {
        assert_eq!(without_reason(LOCK, "| `crc32c` |  |"), ["crc32c"]);
    }

    #[test]
    fn name_must_match_fully() {
        assert_eq!(without_reason(LOCK, "| `crc32` | Checksum |"), ["crc32c"]);
    }

    #[test]
    fn crates_of_the_workspace_need_no_reason() {
        let lock = "[[package]]\nname = \"xtask\"\nversion = \"0.1.0\"\n";
        assert_eq!(without_reason(lock, ""), [""; 0]);
    }
}
