use std::cmp::Ordering;

use semver::Version;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Op {
    Less,
    LessEq,
    Greater,
    GreaterEq,
    Exact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Bound {
    op: Op,
    version: Version,
}

impl Bound {
    fn new(op: Op, version: Version) -> Self {
        Self { op, version }
    }

    fn matches(&self, version: &Version) -> bool {
        let ordering = version.cmp_precedence(&self.version);
        match self.op {
            Op::Less => ordering == Ordering::Less,
            Op::LessEq => ordering != Ordering::Greater,
            Op::Greater => ordering == Ordering::Greater,
            Op::GreaterEq => ordering != Ordering::Less,
            Op::Exact => ordering == Ordering::Equal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputOp {
    None,
    Eq,
    Gt,
    Gte,
    Lt,
    Lte,
    Tilde,
    Caret,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Partial {
    major: Option<u64>,
    minor: Option<u64>,
    patch: Option<u64>,
    pre: Option<String>,
}

fn strip_build(raw: &str) -> &str {
    raw.split('+').next().unwrap_or(raw)
}

fn next(value: u64) -> Option<u64> {
    value.checked_add(1)
}

fn version_of(major: u64, minor: u64, patch: u64, pre: Option<&str>) -> Option<Version> {
    let raw = match pre {
        Some(pre) if !pre.is_empty() => format!("{major}.{minor}.{patch}-{pre}"),
        _ => format!("{major}.{minor}.{patch}"),
    };
    Version::parse(&raw).ok()
}

fn parse_partial(raw: &str) -> Option<Partial> {
    let raw = strip_build(raw.trim());
    let raw = raw.trim_start_matches(['v', 'V', '=']);
    if raw.is_empty() {
        return None;
    }
    let (core, pre) = match raw.split_once('-') {
        Some((core, pre)) => (core, Some(pre.to_string())),
        None => (raw, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut numbers: [Option<u64>; 3] = [None, None, None];
    let mut wildcard = false;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return None;
        }
        let is_wildcard = *part == "*" || part.eq_ignore_ascii_case("x");
        if is_wildcard {
            wildcard = true;
            continue;
        }
        if wildcard {
            return None;
        }
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        numbers[index] = Some(part.parse::<u64>().ok()?);
    }
    if wildcard && pre.is_some() || pre.as_deref() == Some("") {
        return None;
    }
    Some(Partial {
        major: numbers[0],
        minor: numbers[1],
        patch: numbers[2],
        pre,
    })
}

fn split_op(token: &str) -> (InputOp, &str) {
    for (prefix, op) in [
        (">=", InputOp::Gte),
        ("<=", InputOp::Lte),
        ("~>", InputOp::Tilde),
        (">", InputOp::Gt),
        ("<", InputOp::Lt),
        ("=", InputOp::Eq),
        ("~", InputOp::Tilde),
        ("^", InputOp::Caret),
    ] {
        if let Some(rest) = token.strip_prefix(prefix) {
            return (op, rest);
        }
    }
    (InputOp::None, token)
}

fn add_caret(partial: &Partial, bounds: &mut Vec<Bound>) -> Option<()> {
    let Some(major) = partial.major else {
        return Some(());
    };
    match (partial.minor, partial.patch) {
        (None, _) => {
            bounds.push(Bound::new(
                Op::GreaterEq,
                version_of(major, 0, 0, Some("0"))?,
            ));
            bounds.push(Bound::new(
                Op::Less,
                version_of(next(major)?, 0, 0, Some("0"))?,
            ));
        }
        (Some(minor), None) => {
            if major == 0 {
                bounds.push(Bound::new(
                    Op::GreaterEq,
                    version_of(0, minor, 0, Some("0"))?,
                ));
                bounds.push(Bound::new(
                    Op::Less,
                    version_of(0, next(minor)?, 0, Some("0"))?,
                ));
            } else {
                bounds.push(Bound::new(
                    Op::GreaterEq,
                    version_of(major, minor, 0, Some("0"))?,
                ));
                bounds.push(Bound::new(
                    Op::Less,
                    version_of(next(major)?, 0, 0, Some("0"))?,
                ));
            }
        }
        (Some(minor), Some(patch)) => {
            bounds.push(Bound::new(
                Op::GreaterEq,
                version_of(major, minor, patch, partial.pre.as_deref())?,
            ));
            let upper = if major == 0 {
                if minor == 0 {
                    version_of(0, 0, next(patch)?, Some("0"))?
                } else {
                    version_of(0, next(minor)?, 0, Some("0"))?
                }
            } else {
                version_of(next(major)?, 0, 0, Some("0"))?
            };
            bounds.push(Bound::new(Op::Less, upper));
        }
    }
    Some(())
}

fn add_tilde(partial: &Partial, bounds: &mut Vec<Bound>) -> Option<()> {
    let Some(major) = partial.major else {
        return Some(());
    };
    match (partial.minor, partial.patch) {
        (None, _) => {
            bounds.push(Bound::new(Op::GreaterEq, version_of(major, 0, 0, None)?));
            bounds.push(Bound::new(
                Op::Less,
                version_of(next(major)?, 0, 0, Some("0"))?,
            ));
        }
        (Some(minor), None) => {
            bounds.push(Bound::new(
                Op::GreaterEq,
                version_of(major, minor, 0, None)?,
            ));
            bounds.push(Bound::new(
                Op::Less,
                version_of(major, next(minor)?, 0, Some("0"))?,
            ));
        }
        (Some(minor), Some(patch)) => {
            bounds.push(Bound::new(
                Op::GreaterEq,
                version_of(major, minor, patch, partial.pre.as_deref())?,
            ));
            bounds.push(Bound::new(
                Op::Less,
                version_of(major, next(minor)?, 0, Some("0"))?,
            ));
        }
    }
    Some(())
}

fn push_single(
    op: InputOp,
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<&str>,
    bounds: &mut Vec<Bound>,
) -> Option<()> {
    let bound_op = match op {
        InputOp::None | InputOp::Eq => Op::Exact,
        InputOp::Gt => Op::Greater,
        InputOp::Gte => Op::GreaterEq,
        InputOp::Lt => Op::Less,
        InputOp::Lte => Op::LessEq,
        InputOp::Tilde | InputOp::Caret => return None,
    };
    bounds.push(Bound::new(bound_op, version_of(major, minor, patch, pre)?));
    Some(())
}

fn add_range_comparator(op: InputOp, partial: &Partial, bounds: &mut Vec<Bound>) -> Option<()> {
    let Some(major) = partial.major else {
        if matches!(op, InputOp::Gt | InputOp::Lt) {
            bounds.push(Bound::new(Op::Less, version_of(0, 0, 0, Some("0"))?));
        }
        return Some(());
    };
    let x_minor = partial.minor.is_none();
    let x_patch = x_minor || partial.patch.is_none();
    if matches!(op, InputOp::Gt | InputOp::Gte | InputOp::Lt | InputOp::Lte) && x_patch {
        let mut major = major;
        let mut minor = partial.minor.unwrap_or(0);
        let mut next_op = op;
        if op == InputOp::Gt {
            next_op = InputOp::Gte;
            if x_minor {
                major = next(major)?;
                minor = 0;
            } else {
                minor = next(minor)?;
            }
        } else if op == InputOp::Lte {
            next_op = InputOp::Lt;
            if x_minor {
                major = next(major)?;
            } else {
                minor = next(minor)?;
            }
        }
        return push_single(next_op, major, minor, 0, Some("0"), bounds);
    }
    if x_minor {
        bounds.push(Bound::new(
            Op::GreaterEq,
            version_of(major, 0, 0, Some("0"))?,
        ));
        bounds.push(Bound::new(
            Op::Less,
            version_of(next(major)?, 0, 0, Some("0"))?,
        ));
        return Some(());
    }
    let minor = partial.minor?;
    if x_patch {
        bounds.push(Bound::new(
            Op::GreaterEq,
            version_of(major, minor, 0, Some("0"))?,
        ));
        bounds.push(Bound::new(
            Op::Less,
            version_of(major, next(minor)?, 0, Some("0"))?,
        ));
        return Some(());
    }
    push_single(
        op,
        major,
        minor,
        partial.patch?,
        partial.pre.as_deref(),
        bounds,
    )
}

fn add_hyphen(from: &Partial, to: &Partial, bounds: &mut Vec<Bound>) -> Option<()> {
    if let Some(major) = from.major {
        match (from.minor, from.patch) {
            (None, _) => {
                bounds.push(Bound::new(
                    Op::GreaterEq,
                    version_of(major, 0, 0, Some("0"))?,
                ));
            }
            (Some(minor), None) => {
                bounds.push(Bound::new(
                    Op::GreaterEq,
                    version_of(major, minor, 0, Some("0"))?,
                ));
            }
            (Some(minor), Some(patch)) => {
                let pre = from.pre.as_deref().or(Some("0"));
                bounds.push(Bound::new(
                    Op::GreaterEq,
                    version_of(major, minor, patch, pre)?,
                ));
            }
        }
    }
    if let Some(major) = to.major {
        match (to.minor, to.patch) {
            (None, _) => {
                bounds.push(Bound::new(
                    Op::Less,
                    version_of(next(major)?, 0, 0, Some("0"))?,
                ));
            }
            (Some(minor), None) => {
                bounds.push(Bound::new(
                    Op::Less,
                    version_of(major, next(minor)?, 0, Some("0"))?,
                ));
            }
            (Some(minor), Some(patch)) => match to.pre.as_deref() {
                Some(pre) => {
                    bounds.push(Bound::new(
                        Op::LessEq,
                        version_of(major, minor, patch, Some(pre))?,
                    ));
                }
                None => {
                    bounds.push(Bound::new(
                        Op::Less,
                        version_of(major, minor, next(patch)?, Some("0"))?,
                    ));
                }
            },
        }
    }
    Some(())
}

fn add_comparator(token: &str, bounds: &mut Vec<Bound>) -> Option<()> {
    let (op, rest) = split_op(strip_build(token));
    let rest = rest.trim();
    if rest.is_empty() {
        return Some(());
    }
    let partial = parse_partial(rest)?;
    match op {
        InputOp::Caret => add_caret(&partial, bounds),
        InputOp::Tilde => add_tilde(&partial, bounds),
        _ => add_range_comparator(op, &partial, bounds),
    }
}

fn join_operators(tokens: &[&str]) -> Vec<String> {
    const OPERATORS: [&str; 8] = [">=", "<=", "~>", ">", "<", "=", "~", "^"];
    let mut joined = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        if OPERATORS.contains(&token)
            && index + 1 < tokens.len()
            && !OPERATORS.contains(&tokens[index + 1])
            && tokens[index + 1] != "-"
        {
            joined.push(format!("{token}{}", tokens[index + 1]));
            index += 2;
            continue;
        }
        joined.push(token.to_string());
        index += 1;
    }
    joined
}

fn parse_set(raw: &str) -> Option<Vec<Bound>> {
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return Some(Vec::new());
    }
    let tokens = join_operators(&tokens);
    let mut bounds = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if index + 2 < tokens.len() && tokens[index + 1] == "-" {
            let from = parse_partial(&tokens[index])?;
            let to = parse_partial(&tokens[index + 2])?;
            add_hyphen(&from, &to, &mut bounds)?;
            index += 3;
            continue;
        }
        add_comparator(&tokens[index], &mut bounds)?;
        index += 1;
    }
    Some(bounds)
}

pub(super) fn parse_range(raw: &str) -> Option<Vec<Vec<Bound>>> {
    if raw.trim().is_empty() {
        return None;
    }
    raw.split("||").map(parse_set).collect()
}

pub(super) fn matches(sets: &[Vec<Bound>], version: &Version) -> bool {
    sets.iter()
        .any(|set| set.iter().all(|bound| bound.matches(version)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(runtime: &str, range: &str) -> bool {
        let version = Version::parse(runtime).unwrap();
        parse_range(range).is_some_and(|sets| matches(&sets, &version))
    }

    #[test]
    fn include_prerelease_matches_node_semver_oracle() {
        let cases: &[(&str, &str, bool)] = &[
            ("0.3.0-rc.4", "^0.3.0-rc.3", true),
            ("0.3.0-rc.4", "^0.3.0", false),
            ("0.3.0-rc.4", ">=0.3.0-rc.1 <0.4.0", true),
            ("0.3.0-rc.4", ">=0.3.0-rc.1 <0.4.0-0", true),
            ("0.3.0-rc.4", "0.3.0-rc.3", false),
            ("0.3.0", "0.3.0-rc.3", false),
            ("0.2.0-rc.1", "^0.1.7", false),
            ("0.1.8-rc.1", "^0.1.7-rc.1", true),
            ("0.1.7-rc.2", "^0.1.7-rc.1", true),
            ("0.3.0-rc.4", ">= 0.3.0-rc.1 < 0.4.0", true),
            ("0.3.0-rc.4", "0.3.0 - 0.4.0", true),
            ("0.3.0-rc.4", "0.4.0 - 0.5.0", false),
            ("0.3.0-rc.4", "0.3.0-rc.4 - 0.3.0", true),
            ("0.3.0-rc.4", "0.3.0-rc.4 - 0.3.0-rc.5", true),
            ("0.3.0-rc.4", "0.3", true),
            ("0.3.0-rc.4", "0.3.x", true),
            ("0.3.0-rc.4", "*", true),
            ("0.3.0-rc.4", "x", true),
            ("0.3.0-rc.4", "latest", false),
            ("0.3.0-rc.4", "v0.3.0-rc.3", false),
            ("0.3.0-rc.4", "v0.3.0-rc.4", true),
            ("0.3.0-rc.4", "^v0.3.0-rc.3", true),
            ("0.3.0-rc.4", "=0.3.0-rc.4", true),
            ("0.3.0-rc.4", "0.3.0", false),
            ("0.3.0-rc.4", "0.3.0-0", false),
            ("0.3.0-rc.4", ">=0.3.0-rc.4", true),
            ("0.3.0-rc.4", ">0.3.0-rc.3", true),
            ("0.3.0-rc.4", "<=0.3.0-rc.4", true),
            ("0.3.0", "^0.3.0-0", true),
            ("0.4.0-rc.1", "^0.3.0-rc.1", false),
            ("0.3.0-rc.4", "0.2.0 || 0.3.0-rc.4", true),
            ("0.3.0-rc.4", "^0.2.0 || ^0.3.0-rc.3", true),
            ("0.3.0-rc.4", ">=0.3.0-rc.3 <0.4.0-0 || ^0.5.0", true),
            ("0.3.0-rc.4", "<=0.3.0-rc.3", false),
            ("0.3.0-rc.4", "<=0.3", true),
            ("0.3.0-rc.4", ">0.3", false),
            ("0.3.0-rc.4", "<0.4", true),
            ("0.3.0-rc.4", ">=0.3.x", true),
            ("0.3.0-rc.4", "~0.3", false),
            ("0.3.0-rc.4", "~0.3.0-rc.1", true),
            ("0.3.0-rc.4", "~0.2", false),
            ("0.3.0-rc.4", "^0.3.0-rc.3 || ^1.0.0", true),
            ("0.3.0-rc.4", "0.3.0-rc.4+build.1", true),
            ("0.3.0-rc.4", "^0.3.0-rc.4+build.1", true),
            ("0.3.0+build", "^0.3.0", true),
            ("0.3.0", "^0.3.0", true),
            ("0.3.0", "~0.3.0", true),
            ("0.3.0", "0.3", true),
            ("0.3.0-rc.4", "~>0.3.0-rc.1", true),
            ("0.3.0-rc.4", "^0.0.0", false),
            ("0.3.0-rc.4", "0.0.x", false),
            ("0.3.0-rc.4", ">=0.0.0-0", true),
            ("0.3.0-rc.4", "<0.0.0-0", false),
            ("0.3.0-rc.4", ">1.2", false),
            ("0.3.0-rc.4", ">=1.0.0 || ", true),
            ("0.3.0-rc.4", "||", true),
            ("0.1.7", "^0.1.0", true),
            ("0.2.0", "^0.1.0", false),
            ("1.2.3", "1.2.3", true),
            ("1.2.4", "1.2.3", false),
            ("1.2.3", "=1.2.3", true),
            ("1.2.3", "^1.2", true),
            ("1.3.0", "^1.2", true),
            ("2.0.0", "^1.2", false),
            ("1.2.5", "~1.2", true),
            ("1.3.0", "~1.2", false),
            ("1.2.3", "1.2 - 1.3", true),
            ("1.3.5", "1.2 - 1.3", true),
            ("1.4.0", "1.2 - 1.3", false),
        ];
        for (runtime, range, expected) in cases {
            assert_eq!(
                check(runtime, range),
                *expected,
                "{runtime} against {range:?}"
            );
        }
    }

    #[test]
    fn invalid_ranges_are_rejected_as_a_whole() {
        for range in [
            "",
            "   ",
            "garbage",
            "not a range",
            ">>>1.0.0",
            "workspace:^",
            "workspace:^0.3.0",
            "catalog:",
            "catalog:^0.3.0",
            ">=1.0.0, <2.0.0",
            "1.2.3.4",
            "^0.3.0 || garbage",
            "v",
            "01.2.3",
            "1.2.3-",
            "1.x.3",
        ] {
            assert!(parse_range(range).is_none(), "{range:?} must be invalid");
        }
    }
}
