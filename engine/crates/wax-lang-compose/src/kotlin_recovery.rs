//! Recovery metadata for permissive Kotlin parsing.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use crate::kotlin_ast::{ParseBudget, ParseTimedOut, syntax_problems_from_tree};

#[allow(dead_code)]
pub(crate) const MAX_RECOVERY_ATTEMPTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ByteRange {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

impl ByteRange {
    pub(crate) fn new(start: usize, end: usize) -> Option<Self> {
        (start <= end).then_some(Self { start, end })
    }

    #[allow(dead_code)]
    pub(crate) fn contains(self, byte: usize) -> bool {
        self.start <= byte && byte < self.end
    }

    pub(crate) fn contains_node(self, node: tree_sitter::Node<'_>) -> bool {
        self.start <= node.start_byte() && node.end_byte() <= self.end
    }

    fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SyntaxFamily {
    SuspendLambda,
    SoftKeywordFunctionName,
    WhenGuard,
    AnnotatedFunctionType,
    ExplicitBackingField,
    ContextParameter,
    ContextReceiver,
    AnnotatedTypeArgument,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ComponentScopePolicy {
    Inherit,
    ComposableLambda,
    Exclude,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyntaxRegion {
    pub(crate) source: ByteRange,
    pub(crate) body: Option<ByteRange>,
    pub(crate) family: SyntaxFamily,
    pub(crate) component_scope: ComponentScopePolicy,
}

/// True when `node` sits in a known syntax region's source span but outside its body.
///
/// Type annotations and masked prefixes are excluded from token/style walks, while
/// preserved bodies (for example explicit-field initializers) remain extractable.
pub(crate) fn node_in_type_annotation_range(
    node: tree_sitter::Node<'_>,
    regions: &[SyntaxRegion],
) -> bool {
    regions.iter().any(|region| {
        region.source.contains_node(node)
            && !region.body.is_some_and(|body| body.contains_node(node))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SyntaxProblem {
    pub(crate) range: ByteRange,
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) family: SyntaxFamily,
    pub(crate) recovered_later_source: bool,
}

#[allow(dead_code)]
#[derive(Debug)]
pub(crate) struct ParsePass {
    pub(crate) tree: tree_sitter::Tree,
    pub(crate) clean: Vec<ByteRange>,
    pub(crate) priority: u16,
}

/// Additional parse passes recovered after broad syntax gaps.
#[derive(Debug)]
pub(crate) struct ParseRecovery {
    pub(crate) primary_clean: Vec<ByteRange>,
    pub(crate) recovered: Vec<ParsePass>,
    pub(crate) unresolved_problems: Vec<SyntaxProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NormalizedKotlinSource {
    pub(crate) bytes: Vec<u8>,
    pub(crate) regions: Vec<SyntaxRegion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelimiterKind {
    Paren,
    Brace,
    Bracket,
    Angle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BalancedDelimiter {
    open: usize,
    close: usize,
    kind: DelimiterKind,
}

struct LexedKotlin<'a> {
    budget: ParseBudget<'a>,
    bytes: &'a [u8],
    token_starts: Vec<usize>,
    matching_delimiters: BTreeMap<usize, usize>,
    delimiters: Vec<BalancedDelimiter>,
    unbalanced_delimiters: Vec<usize>,
}

impl LexedKotlin<'_> {
    fn next_significant_index(&self, index: usize) -> Option<usize> {
        next_significant_index(self.bytes, index, self.budget)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RecoveryTransform {
    source: ByteRange,
    body: Option<ByteRange>,
    family: SyntaxFamily,
    component_scope: ComponentScopePolicy,
    mask_ranges: Vec<ByteRange>,
}

pub(crate) fn merge_clean_ranges(mut ranges: Vec<ByteRange>) -> Vec<ByteRange> {
    ranges.sort();

    let mut merged: Vec<ByteRange> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(previous) if range.start <= previous.end => {
                previous.end = previous.end.max(range.end);
            }
            _ => merged.push(range),
        }
    }

    merged
}

pub(crate) fn normalize_kotlin_for_parse(
    source: &str,
    budget: ParseBudget<'_>,
) -> Result<NormalizedKotlinSource, ParseTimedOut> {
    let lexed = lex_kotlin(source, budget)?;
    let mut transforms = Vec::new();
    collect_suspend_lambda_transforms(&lexed, &mut transforms)?;
    collect_soft_keyword_function_name_transforms(&lexed, &mut transforms)?;
    collect_when_guard_transforms(&lexed, &mut transforms)?;
    collect_annotated_function_type_transforms(&lexed, &mut transforms)?;
    collect_explicit_backing_field_transforms(&lexed, &mut transforms)?;
    collect_context_transforms(&lexed, &mut transforms)?;
    collect_annotated_type_argument_transforms(&lexed, &mut transforms)?;

    let mut selected = select_non_overlapping_transforms(transforms, budget)?;
    let mut bytes = source.as_bytes().to_vec();

    selected.sort_by_key(|transform| Reverse(transform.source.start));
    for transform in &selected {
        if transform.family == SyntaxFamily::SoftKeywordFunctionName {
            bytes[transform.source.end - 1] = b'_';
        }
        for range in &transform.mask_ranges {
            mask_preserving_lines(&mut bytes, *range, budget)?;
        }
    }

    let mut regions = selected
        .into_iter()
        .map(|transform| SyntaxRegion {
            source: transform.source,
            body: transform.body,
            family: transform.family,
            component_scope: transform.component_scope,
        })
        .collect::<Vec<_>>();
    regions.sort_by_key(|region| (region.source.start, region.source.end, region.family));

    budget.check()?;
    Ok(NormalizedKotlinSource { bytes, regions })
}

fn lex_kotlin<'a>(
    source: &'a str,
    budget: ParseBudget<'a>,
) -> Result<LexedKotlin<'a>, ParseTimedOut> {
    let bytes = source.as_bytes();
    let mut token_starts = Vec::new();
    let mut matching_delimiters = BTreeMap::new();
    let mut delimiters = Vec::new();
    let mut delimiter_stack = Vec::new();
    let mut unbalanced_delimiters = Vec::new();

    let mut index = 0;
    let poll = budget.periodic();
    while index < bytes.len() {
        if poll.expired() {
            budget.check()?;
        }
        match bytes[index] {
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index = skip_line_comment(bytes, index + 2, budget);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = skip_block_comment(bytes, index + 2, budget);
            }
            b'"' if bytes.get(index + 1) == Some(&b'"') && bytes.get(index + 2) == Some(&b'"') => {
                index = skip_triple_quoted_string(bytes, index + 3, budget);
            }
            b'"' => {
                index = skip_quoted_literal(bytes, index + 1, b'"', budget);
            }
            b'\'' => {
                index = skip_quoted_literal(bytes, index + 1, b'\'', budget);
            }
            b'`' => {
                index = skip_backticked_identifier(bytes, index + 1, budget);
            }
            b'(' => {
                delimiter_stack.push((index, DelimiterKind::Paren));
                index += 1;
            }
            b')' => {
                close_delimiter(
                    &mut delimiter_stack,
                    &mut matching_delimiters,
                    &mut delimiters,
                    &mut unbalanced_delimiters,
                    index,
                    DelimiterKind::Paren,
                    true,
                );
                index += 1;
            }
            b'{' => {
                delimiter_stack.push((index, DelimiterKind::Brace));
                index += 1;
            }
            b'}' => {
                close_delimiter(
                    &mut delimiter_stack,
                    &mut matching_delimiters,
                    &mut delimiters,
                    &mut unbalanced_delimiters,
                    index,
                    DelimiterKind::Brace,
                    true,
                );
                index += 1;
            }
            b'[' => {
                delimiter_stack.push((index, DelimiterKind::Bracket));
                index += 1;
            }
            b']' => {
                close_delimiter(
                    &mut delimiter_stack,
                    &mut matching_delimiters,
                    &mut delimiters,
                    &mut unbalanced_delimiters,
                    index,
                    DelimiterKind::Bracket,
                    true,
                );
                index += 1;
            }
            b'<' if is_probable_angle_open(bytes, index, budget) => {
                delimiter_stack.push((index, DelimiterKind::Angle));
                index += 1;
            }
            b'>' if bytes.get(index.wrapping_sub(1)) != Some(&b'-') => {
                close_delimiter(
                    &mut delimiter_stack,
                    &mut matching_delimiters,
                    &mut delimiters,
                    &mut unbalanced_delimiters,
                    index,
                    DelimiterKind::Angle,
                    false,
                );
                index += 1;
            }
            b'@' => {
                token_starts.push(index);
                index += 1;
            }
            byte if is_identifier_start_byte(byte) => {
                token_starts.push(index);
                index += 1;
                while index < bytes.len() && is_identifier_byte(bytes[index]) {
                    if poll.expired() {
                        budget.check()?;
                    }
                    index += 1;
                }
            }
            _ => index += 1,
        }
    }

    unbalanced_delimiters.extend(delimiter_stack.into_iter().map(|(open, _)| open));
    unbalanced_delimiters.sort_unstable();
    delimiters.sort_by_key(|delimiter| (delimiter.open, delimiter.close));

    budget.check()?;
    Ok(LexedKotlin {
        budget,
        bytes,
        token_starts,
        matching_delimiters,
        delimiters,
        unbalanced_delimiters,
    })
}

pub(crate) fn recover_parse_passes(
    parser: &mut tree_sitter::Parser,
    normalized: &[u8],
    primary: &tree_sitter::Tree,
    budget: ParseBudget<'_>,
) -> Result<ParseRecovery, ParseTimedOut> {
    let root = primary.root_node();
    if !root.has_error() {
        return Ok(ParseRecovery {
            primary_clean: complement_problem_ranges(normalized.len(), &[]),
            recovered: Vec::new(),
            unresolved_problems: Vec::new(),
        });
    }

    let mut unresolved_problems = syntax_problems_from_tree(root, budget)?;
    let primary_ranges = unresolved_problems
        .iter()
        .map(|problem| problem.range)
        .collect::<Vec<_>>();
    let boundaries = safe_recovery_boundaries(normalized, budget)?;
    let mut working_problems = unresolved_problems.clone();
    let mut recovered = Vec::new();
    let mut tried = BTreeSet::new();
    let mut prior_offset = 0usize;
    let mut attempts = 0usize;
    let mut recovered_later_source = false;

    'recovery: while attempts < MAX_RECOVERY_ATTEMPTS {
        budget.check()?;
        let Some(problem) = working_problems
            .iter()
            .find(|problem| problem.range.start >= prior_offset)
            .cloned()
        else {
            break;
        };

        let mut accepted = false;
        for &boundary in boundaries
            .iter()
            .filter(|boundary| **boundary > problem.range.start)
        {
            budget.check()?;
            if !tried.insert((problem.range.start, boundary)) {
                continue;
            }
            if attempts >= MAX_RECOVERY_ATTEMPTS {
                break 'recovery;
            }
            attempts += 1;

            let mut masked = normalized.to_vec();
            let Some(mask_range) = ByteRange::new(problem.range.start, boundary) else {
                continue;
            };
            mask_preserving_lines(&mut masked, mask_range, budget)?;
            let Some(tree) = budget.parse(parser, &masked)? else {
                continue;
            };
            let next_problems = syntax_problems_from_tree(tree.root_node(), budget)?;
            let next_after_boundary = next_problems
                .iter()
                .find(|next| next.range.start >= boundary);
            let next_problem_start =
                next_after_boundary.map_or(normalized.len(), |next| next.range.start);
            let Some(clean) = ByteRange::new(boundary, next_problem_start) else {
                continue;
            };
            // Accept only when the clean suffix advances past the prior offset and
            // contains real syntax; failed boundaries try the next later offset.
            let next_progresses =
                next_after_boundary.is_none_or(|next| next.range.start > prior_offset);
            if clean.start >= clean.end
                || !next_progresses
                || !contains_named_declaration_or_statement(tree.root_node(), clean, budget)?
            {
                continue;
            }

            recovered_later_source = true;
            recovered.push(ParsePass {
                tree,
                clean: vec![clean],
                priority: (recovered.len() + 1) as u16,
            });
            working_problems = next_problems;
            prior_offset = next_problem_start;
            accepted = true;
            if next_problem_start >= normalized.len() {
                break 'recovery;
            }
            break;
        }

        if !accepted {
            break;
        }
    }

    if recovered_later_source {
        for problem in &mut unresolved_problems {
            problem.recovered_later_source = true;
        }
    }

    let recovery = ParseRecovery {
        primary_clean: complement_problem_ranges(normalized.len(), &primary_ranges),
        recovered,
        unresolved_problems,
    };
    budget.check()?;
    Ok(recovery)
}

fn safe_recovery_boundaries(
    source: &[u8],
    budget: ParseBudget<'_>,
) -> Result<Vec<usize>, ParseTimedOut> {
    let Ok(source) = std::str::from_utf8(source) else {
        return Ok(Vec::new());
    };
    let lexed = lex_kotlin(source, budget)?;
    if !lexed.unbalanced_delimiters.is_empty() {
        return Ok(Vec::new());
    }

    let mut boundaries = BTreeSet::new();
    for &token in &lexed.token_starts {
        budget.check()?;
        let in_brace = lexed.delimiters.iter().any(|delimiter| {
            delimiter.kind == DelimiterKind::Brace
                && delimiter.open < token
                && token < delimiter.close
        });
        let at_type_member = in_brace && is_immediate_type_member(&lexed, token);
        if (!in_brace || at_type_member)
            && [
                b"class".as_slice(),
                b"data",
                b"enum",
                b"fun",
                b"interface",
                b"object",
                b"typealias",
                b"val",
                b"var",
            ]
            .iter()
            .any(|keyword| starts_with_keyword(lexed.bytes, token, keyword))
        {
            boundaries.insert(token);
        }
        if (!in_brace || at_type_member)
            && let Some(statement_start) =
                statement_start_after_line_or_semicolon(lexed.bytes, token, budget)
        {
            boundaries.insert(statement_start);
        }
    }
    budget.check()?;
    Ok(boundaries.into_iter().collect())
}

fn is_immediate_type_member(lexed: &LexedKotlin<'_>, token: usize) -> bool {
    let Some(body) = smallest_enclosing_delimiter(lexed, token, DelimiterKind::Brace) else {
        return false;
    };
    if !is_top_level_in_range(lexed, token, body.start + 1, body.end - 1) {
        return false;
    }

    let search_start = smallest_enclosing_delimiter(lexed, body.start, DelimiterKind::Brace)
        .map_or(0, |parent| parent.start + 1);
    lexed
        .token_starts
        .iter()
        .copied()
        .rev()
        .filter(|candidate| search_start <= *candidate && *candidate < body.start)
        .filter(|candidate| is_top_level_in_range(lexed, *candidate, search_start, body.start))
        .any(|candidate| {
            starts_with_keyword(lexed.bytes, candidate, b"class")
                || starts_with_keyword(lexed.bytes, candidate, b"object")
                || starts_with_keyword(lexed.bytes, candidate, b"interface")
                || starts_with_keyword(lexed.bytes, candidate, b"enum")
        })
}

fn statement_start_after_line_or_semicolon(
    bytes: &[u8],
    token: usize,
    _budget: ParseBudget<'_>,
) -> Option<usize> {
    let newline = bytes[..token]
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, byte)| (*byte == b'\n').then_some(index));
    let line_start = newline.map_or(0, |index| index + 1);
    let after_semicolon = bytes[..token]
        .iter()
        .rev()
        .find(|byte| !byte.is_ascii_whitespace())
        .is_some_and(|byte| *byte == b';');
    let at_line_start = bytes[line_start..token]
        .iter()
        .all(|byte| byte.is_ascii_whitespace());
    (after_semicolon || at_line_start).then_some(newline.map_or(token, |index| index + 1))
}

fn contains_named_declaration_or_statement(
    root: tree_sitter::Node<'_>,
    clean: ByteRange,
    budget: ParseBudget<'_>,
) -> Result<bool, ParseTimedOut> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        budget.check()?;
        if node.is_named()
            && clean.contains_node(node)
            && (node.kind().ends_with("_declaration") || node.kind().ends_with("_statement"))
        {
            return Ok(true);
        }
        let mut cursor = node.walk();
        stack.extend(node.named_children(&mut cursor));
    }
    Ok(false)
}

fn complement_problem_ranges(source_len: usize, problems: &[ByteRange]) -> Vec<ByteRange> {
    let mut clean = Vec::new();
    let mut start = 0;
    for problem in merge_clean_ranges(problems.to_vec()) {
        if start < problem.start {
            clean.push(ByteRange {
                start,
                end: problem.start,
            });
        }
        start = start.max(problem.end);
    }
    if start < source_len {
        clean.push(ByteRange {
            start,
            end: source_len,
        });
    }
    clean
}

fn close_delimiter(
    stack: &mut Vec<(usize, DelimiterKind)>,
    matching_delimiters: &mut BTreeMap<usize, usize>,
    delimiters: &mut Vec<BalancedDelimiter>,
    unbalanced_delimiters: &mut Vec<usize>,
    close: usize,
    expected: DelimiterKind,
    record_unmatched: bool,
) {
    if let Some((open, kind)) = stack.last().copied()
        && kind == expected
    {
        let _ = stack.pop();
        matching_delimiters.insert(open, close);
        delimiters.push(BalancedDelimiter { open, close, kind });
    } else if record_unmatched || stack.iter().any(|(_, kind)| *kind == expected) {
        unbalanced_delimiters.push(close);
    }
}

fn collect_suspend_lambda_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        if !starts_with_keyword(lexed.bytes, token_start, b"suspend") {
            continue;
        }

        let keyword_end = token_start + "suspend".len();
        let Some(block_start) = lexed.next_significant_index(keyword_end) else {
            continue;
        };
        if lexed.bytes.get(block_start) != Some(&b'{') {
            continue;
        }
        let Some(block_end) = lexed.matching_delimiters.get(&block_start).copied() else {
            continue;
        };
        let Some(source) = ByteRange::new(token_start, block_end + 1) else {
            continue;
        };
        let Some(body) = ByteRange::new(block_start, block_end + 1) else {
            continue;
        };
        let Some(mask) = ByteRange::new(token_start, keyword_end) else {
            continue;
        };
        out.push(RecoveryTransform {
            source,
            body: Some(body),
            family: SyntaxFamily::SuspendLambda,
            component_scope: ComponentScopePolicy::Exclude,
            mask_ranges: vec![mask],
        });
    }
    lexed.budget.check()
}

fn collect_soft_keyword_function_name_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for (token_index, &token_start) in lexed.token_starts.iter().enumerate() {
        lexed.budget.check()?;
        if !starts_with_keyword(lexed.bytes, token_start, b"suspend") {
            continue;
        }

        let keyword_end = token_start + "suspend".len();
        if lexed
            .next_significant_index(keyword_end)
            .and_then(|index| lexed.bytes.get(index))
            != Some(&b'(')
        {
            continue;
        }
        let Some(fun_start) = lexed.token_starts[..token_index]
            .iter()
            .rev()
            .copied()
            .take_while(|_| !lexed.budget.expired())
            .find(|start| starts_with_keyword(lexed.bytes, *start, b"fun"))
        else {
            continue;
        };
        if !function_name_follows_fun(lexed, fun_start, token_start) {
            continue;
        }

        let Some(source) = ByteRange::new(token_start, keyword_end) else {
            continue;
        };
        out.push(RecoveryTransform {
            source,
            body: None,
            family: SyntaxFamily::SoftKeywordFunctionName,
            component_scope: ComponentScopePolicy::Inherit,
            mask_ranges: Vec::new(),
        });
    }
    lexed.budget.check()
}

fn function_name_follows_fun(lexed: &LexedKotlin<'_>, fun_start: usize, name_start: usize) -> bool {
    let Some(mut prefix_start) = lexed.next_significant_index(fun_start + "fun".len()) else {
        return false;
    };
    if lexed.bytes.get(prefix_start) == Some(&b'<') {
        let Some(type_parameters_end) = lexed.matching_delimiters.get(&prefix_start).copied()
        else {
            return false;
        };
        let Some(next) = lexed.next_significant_index(type_parameters_end + 1) else {
            return false;
        };
        prefix_start = next;
    }
    if prefix_start == name_start {
        return true;
    }
    if prefix_start > name_start {
        return false;
    }

    extension_receiver_prefix_is_valid(lexed, prefix_start, name_start)
}

fn extension_receiver_prefix_is_valid(lexed: &LexedKotlin<'_>, start: usize, end: usize) -> bool {
    let mut last = None;
    let mut index = start;
    while index < end && !lexed.budget.expired() {
        if let Some(close) = lexed.matching_delimiters.get(&index).copied()
            && close < end
        {
            last = Some(lexed.bytes[close]);
            index = close + 1;
            continue;
        }
        match lexed.bytes[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b'/' if lexed.bytes.get(index + 1) == Some(&b'/') => {
                index = skip_line_comment(lexed.bytes, index + 2, lexed.budget);
            }
            b'/' if lexed.bytes.get(index + 1) == Some(&b'*') => {
                index = skip_block_comment(lexed.bytes, index + 2, lexed.budget);
            }
            b'{' | b'}' | b'=' | b';' => return false,
            byte => {
                last = Some(byte);
                index += 1;
            }
        }
    }
    last == Some(b'.')
}

fn collect_when_guard_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        let Some((body_open, body_close)) = when_body_range(lexed, token_start) else {
            continue;
        };

        for &inner_start in &lexed.token_starts {
            lexed.budget.check()?;
            if inner_start <= body_open || inner_start >= body_close {
                continue;
            }
            if !starts_with_keyword(lexed.bytes, inner_start, b"if")
                || !is_top_level_in_range(lexed, inner_start, body_open + 1, body_close)
            {
                continue;
            }

            let entry_start = first_non_whitespace_on_line(lexed.bytes, inner_start);
            if entry_start >= inner_start {
                continue;
            }
            // `pattern if guard -> body` has no arrow before `if`. An arrow between
            // the entry start and `if` means this is a when-arm body expression
            // (`-> if (cond) …`), not a when-guard.
            if find_top_level_arrow(lexed, entry_start, inner_start).is_some() {
                continue;
            }

            let Some(arrow) = find_top_level_arrow(lexed, inner_start, body_close) else {
                continue;
            };
            let Some(body_start) = lexed.next_significant_index(arrow + 2) else {
                continue;
            };
            let body_end = expression_end(lexed, body_start, body_close);
            let entry_end = line_content_end(lexed.bytes, body_end);
            let Some(source) = ByteRange::new(entry_start, entry_end) else {
                continue;
            };
            let Some(body) = ByteRange::new(body_start, body_end) else {
                continue;
            };
            let Some(mask) = ByteRange::new(inner_start, arrow) else {
                continue;
            };
            out.push(RecoveryTransform {
                source,
                body: Some(body),
                family: SyntaxFamily::WhenGuard,
                component_scope: ComponentScopePolicy::Inherit,
                mask_ranges: vec![mask],
            });
        }
    }
    lexed.budget.check()
}

fn when_body_range(lexed: &LexedKotlin<'_>, when_start: usize) -> Option<(usize, usize)> {
    if !starts_with_keyword(lexed.bytes, when_start, b"when") {
        return None;
    }
    let condition_open = lexed.next_significant_index(when_start + "when".len())?;
    if lexed.bytes.get(condition_open) != Some(&b'(') {
        return None;
    }
    let condition_close = lexed.matching_delimiters.get(&condition_open).copied()?;
    let body_open = lexed.next_significant_index(condition_close + 1)?;
    if lexed.bytes.get(body_open) != Some(&b'{') {
        return None;
    }
    let body_close = lexed.matching_delimiters.get(&body_open).copied()?;
    Some((body_open, body_close))
}

fn collect_annotated_function_type_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        if !starts_with_keyword(lexed.bytes, token_start, b"Composable")
            || token_start == 0
            || lexed.bytes[token_start - 1] != b'@'
        {
            continue;
        }

        let annotation_start = token_start - 1;
        let Some(type_open) = lexed.next_significant_index(token_start + "Composable".len()) else {
            continue;
        };
        if lexed.bytes.get(type_open) != Some(&b'(') {
            continue;
        }
        let Some(type_close) = lexed.matching_delimiters.get(&type_open).copied() else {
            continue;
        };
        let direct_outer_arrow = lexed
            .next_significant_index(type_close + 1)
            .filter(|index| {
                lexed.bytes.get(*index) == Some(&b'-') && lexed.bytes.get(*index + 1) == Some(&b'>')
            });

        let (source_end, mask_ranges) = if let Some(arrow) = direct_outer_arrow {
            // The first parentheses are the outer function type's parameter list.
            // The pinned grammar already accepts this shape, so record metadata only.
            (arrow + 2, Vec::new())
        } else {
            // The first parentheses wrap the whole annotated function type.
            // This is the existing grammar-gap recovery and still needs masking.
            if find_top_level_arrow(lexed, type_open + 1, type_close).is_none() {
                continue;
            }
            let source_end = if lexed
                .next_significant_index(type_close + 1)
                .is_some_and(|index| lexed.bytes[index] == b'?')
            {
                lexed
                    .next_significant_index(type_close + 1)
                    .map_or(type_close + 1, |index| index + 1)
            } else {
                type_close + 1
            };
            let Some(open_mask) = ByteRange::new(type_open, type_open + 1) else {
                continue;
            };
            let Some(close_mask) = ByteRange::new(type_close, type_close + 1) else {
                continue;
            };
            (source_end, vec![open_mask, close_mask])
        };
        let initializer_body = lambda_initializer_body(lexed, source_end);
        let Some(source) = ByteRange::new(annotation_start, source_end) else {
            continue;
        };
        out.push(RecoveryTransform {
            source,
            body: initializer_body,
            family: SyntaxFamily::AnnotatedFunctionType,
            component_scope: if initializer_body.is_some() {
                ComponentScopePolicy::ComposableLambda
            } else {
                ComponentScopePolicy::Inherit
            },
            mask_ranges,
        });
    }
    lexed.budget.check()
}

fn collect_explicit_backing_field_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        if !starts_with_keyword(lexed.bytes, token_start, b"field")
            || first_non_whitespace_on_line(lexed.bytes, token_start) != token_start
        {
            continue;
        }

        let Some(class_body) = enclosing_class_or_object_body(lexed, token_start) else {
            continue;
        };
        if preceding_property_start(lexed, class_body, token_start).is_none() {
            continue;
        }

        let statement_end = line_end(lexed.bytes, token_start);
        let Some(equal_index) = find_top_level_byte(lexed, token_start, statement_end, b'=') else {
            continue;
        };
        let Some(initializer_start) = lexed.next_significant_index(equal_index + 1) else {
            continue;
        };
        if initializer_start >= statement_end
            || !has_safe_initializer_boundary(lexed, initializer_start, statement_end)
        {
            continue;
        }
        let initializer_end = expression_end(lexed, initializer_start, statement_end);
        let field_end = line_content_end(lexed.bytes, initializer_end);
        let Some(source) = ByteRange::new(token_start, field_end) else {
            continue;
        };
        let Some(body) = ByteRange::new(initializer_start, initializer_end) else {
            continue;
        };
        let Some(mask) = ByteRange::new(token_start, equal_index) else {
            continue;
        };
        out.push(RecoveryTransform {
            source,
            body: Some(body),
            family: SyntaxFamily::ExplicitBackingField,
            component_scope: ComponentScopePolicy::Exclude,
            mask_ranges: vec![mask],
        });
    }
    lexed.budget.check()
}

fn collect_context_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        if !starts_with_keyword(lexed.bytes, token_start, b"context") {
            continue;
        }

        let Some(open) = lexed.next_significant_index(token_start + "context".len()) else {
            continue;
        };
        if lexed.bytes.get(open) != Some(&b'(') {
            continue;
        }
        let Some(close) = lexed.matching_delimiters.get(&open).copied() else {
            continue;
        };
        let items = split_top_level_items(lexed, open + 1, close);
        if items.is_empty() {
            continue;
        }

        let mut mask_ranges = Vec::new();
        let mut saw_parameter = false;
        let mut valid = true;
        for item in items {
            lexed.budget.check()?;
            if let Some(colon) = find_top_level_byte(lexed, item.start, item.end, b':') {
                let Some(name) = context_parameter_name(lexed.bytes, item, colon, lexed.budget)
                else {
                    valid = false;
                    break;
                };
                if !has_context_type(lexed.bytes, colon + 1, item.end, lexed.budget) {
                    valid = false;
                    break;
                }

                saw_parameter = true;
                mask_ranges.push(name);
                let Some(colon_mask) = ByteRange::new(colon, colon + 1) else {
                    valid = false;
                    break;
                };
                mask_ranges.push(colon_mask);
            } else if !has_context_type(lexed.bytes, item.start, item.end, lexed.budget) {
                valid = false;
                break;
            }
        }
        if !valid {
            continue;
        }

        let Some(source) = ByteRange::new(token_start, close + 1) else {
            continue;
        };
        if saw_parameter && enclosing_class_or_object_body(lexed, token_start).is_some() {
            mask_ranges.clear();
            mask_ranges.push(source);
        }
        out.push(RecoveryTransform {
            source,
            body: None,
            family: if saw_parameter {
                SyntaxFamily::ContextParameter
            } else {
                SyntaxFamily::ContextReceiver
            },
            component_scope: ComponentScopePolicy::Inherit,
            mask_ranges,
        });
    }
    lexed.budget.check()
}

fn collect_annotated_type_argument_transforms(
    lexed: &LexedKotlin<'_>,
    out: &mut Vec<RecoveryTransform>,
) -> Result<(), ParseTimedOut> {
    for &token_start in &lexed.token_starts {
        lexed.budget.check()?;
        if lexed.bytes.get(token_start) != Some(&b'@') {
            continue;
        }
        let annotation_start = token_start;
        let name_start = annotation_start + 1;
        if name_start >= lexed.bytes.len() || !is_annotation_token_byte(lexed.bytes[name_start]) {
            continue;
        }
        let Some(angle_range) =
            smallest_enclosing_delimiter(lexed, annotation_start, DelimiterKind::Angle)
        else {
            continue;
        };
        let Some(annotation_end) = annotation_token_end(lexed.bytes, annotation_start) else {
            continue;
        };
        let next = lexed.next_significant_index(annotation_end);
        let mask_end = match next {
            Some(open) if lexed.bytes[open] == b'(' => {
                let Some(close) = lexed.matching_delimiters.get(&open).copied() else {
                    continue;
                };
                if close >= angle_range.end - 1 {
                    continue;
                }
                close + 1
            }
            _ => annotation_end,
        };
        let Some(type_start) = lexed.next_significant_index(mask_end) else {
            continue;
        };
        if type_start >= angle_range.end - 1
            || !(lexed.bytes[type_start] == b'@'
                || lexed.bytes[type_start] == b'('
                || is_identifier_start_byte(lexed.bytes[type_start]))
        {
            continue;
        }
        let trailing_comma = find_top_level_byte(lexed, type_start, angle_range.end - 1, b',')
            .filter(|comma| lexed.next_significant_index(*comma + 1) == Some(angle_range.end - 1));
        let source_end = trailing_comma.map_or(mask_end, |comma| comma + 1);
        let Some(annotation_mask) = ByteRange::new(annotation_start, mask_end) else {
            continue;
        };
        let mut mask_ranges = vec![annotation_mask];
        if let Some(comma) = trailing_comma {
            let Some(comma_mask) = ByteRange::new(comma, comma + 1) else {
                continue;
            };
            mask_ranges.push(comma_mask);
        }
        let Some(source) = ByteRange::new(annotation_start, source_end) else {
            continue;
        };
        out.push(RecoveryTransform {
            source,
            body: None,
            family: SyntaxFamily::AnnotatedTypeArgument,
            component_scope: ComponentScopePolicy::Exclude,
            mask_ranges,
        });
    }
    lexed.budget.check()
}

fn select_non_overlapping_transforms(
    mut transforms: Vec<RecoveryTransform>,
    budget: ParseBudget<'_>,
) -> Result<Vec<RecoveryTransform>, ParseTimedOut> {
    // Prefer initializer-bearing transforms so nested annotated function types keep the
    // outer ComposableLambda body when an inner parameter type also matches. Among peers,
    // keep the shorter (more specific) span. Overlapping losers still contribute their
    // masks — an outer body winner must not drop nested wrapped-paren recovery.
    transforms.sort_by_key(|transform| {
        (
            Reverse(transform.body.is_some()),
            transform.source.len(),
            transform.source.start,
            transform.source.end,
            transform.family,
        )
    });

    let mut selected: Vec<RecoveryTransform> = Vec::new();
    'candidate: for transform in transforms {
        budget.check()?;
        for existing in &mut selected {
            budget.check()?;
            if transform.source.start < existing.source.end
                && existing.source.start < transform.source.end
            {
                existing.mask_ranges.extend(transform.mask_ranges);
                continue 'candidate;
            }
        }
        selected.push(transform);
    }

    Ok(selected)
}

fn mask_preserving_lines(
    bytes: &mut [u8],
    range: ByteRange,
    budget: ParseBudget<'_>,
) -> Result<(), ParseTimedOut> {
    for chunk in bytes[range.start..range.end].chunks_mut(1024) {
        budget.check()?;
        for byte in chunk {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = b' ';
            }
        }
    }
    Ok(())
}

fn is_probable_angle_open(bytes: &[u8], index: usize, budget: ParseBudget<'_>) -> bool {
    let Some(previous) = previous_non_whitespace_byte(bytes, index, budget) else {
        return false;
    };
    let Some(next) =
        next_significant_index(bytes, index + 1, budget).and_then(|next| bytes.get(next).copied())
    else {
        return false;
    };
    (is_identifier_byte(previous) || matches!(previous, b'>' | b')' | b'?' | b'.'))
        && (next == b'@' || is_identifier_start_byte(next))
}

fn starts_with_keyword(bytes: &[u8], start: usize, keyword: &[u8]) -> bool {
    bytes
        .get(start..start + keyword.len())
        .is_some_and(|found| found == keyword)
        && bytes
            .get(start + keyword.len())
            .is_none_or(|byte| !is_identifier_byte(*byte))
}

fn annotation_token_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut index = start.checked_add(1)?;
    while index < bytes.len() && is_annotation_token_byte(bytes[index]) {
        index += 1;
    }

    (index > start + 1).then_some(index)
}

fn next_significant_index(
    bytes: &[u8],
    mut index: usize,
    budget: ParseBudget<'_>,
) -> Option<usize> {
    while index < bytes.len() && !budget.expired() {
        match bytes[index] {
            byte if byte.is_ascii_whitespace() => index += 1,
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index = skip_line_comment(bytes, index + 2, budget);
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index = skip_block_comment(bytes, index + 2, budget);
            }
            _ => return Some(index),
        }
    }
    None
}

fn previous_non_whitespace_byte(bytes: &[u8], index: usize, budget: ParseBudget<'_>) -> Option<u8> {
    let mut cursor = index.checked_sub(1)?;
    while !budget.expired() {
        let byte = *bytes.get(cursor)?;
        if !byte.is_ascii_whitespace() {
            return Some(byte);
        }
        cursor = cursor.checked_sub(1)?;
    }
    None
}

fn find_top_level_arrow(lexed: &LexedKotlin<'_>, start: usize, end: usize) -> Option<usize> {
    let mut index = start;
    while index + 1 < end && !lexed.budget.expired() {
        if let Some(close) = lexed.matching_delimiters.get(&index).copied()
            && close < end
        {
            index = close + 1;
            continue;
        }
        if lexed.bytes[index] == b'-' && lexed.bytes.get(index + 1) == Some(&b'>') {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn find_top_level_byte(
    lexed: &LexedKotlin<'_>,
    start: usize,
    end: usize,
    needle: u8,
) -> Option<usize> {
    let mut index = start;
    while index < end && !lexed.budget.expired() {
        if let Some(close) = lexed.matching_delimiters.get(&index).copied()
            && close < end
        {
            index = close + 1;
            continue;
        }
        if lexed.bytes[index] == needle {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn is_top_level_in_range(
    lexed: &LexedKotlin<'_>,
    index: usize,
    range_start: usize,
    range_end: usize,
) -> bool {
    let mut cursor = range_start;
    while cursor < index {
        if lexed.budget.expired() {
            return false;
        }
        if let Some(close) = lexed.matching_delimiters.get(&cursor).copied()
            && close < range_end
        {
            if index > cursor && index < close {
                return false;
            }
            cursor = close + 1;
            continue;
        }
        cursor += 1;
    }
    true
}

fn split_top_level_items(lexed: &LexedKotlin<'_>, start: usize, end: usize) -> Vec<ByteRange> {
    let mut items = Vec::new();
    let mut item_start = skip_ascii_whitespace(lexed.bytes, start);
    let mut index = item_start;
    while index < end && !lexed.budget.expired() {
        if let Some(close) = lexed.matching_delimiters.get(&index).copied()
            && close < end
        {
            index = close + 1;
            continue;
        }
        if lexed.bytes[index] == b',' {
            let item_end = trim_trailing_whitespace(lexed.bytes, item_start, index);
            if item_start < item_end
                && let Some(item) = ByteRange::new(item_start, item_end)
            {
                items.push(item);
            }
            item_start = skip_ascii_whitespace(lexed.bytes, index + 1);
        }
        index += 1;
    }
    let item_end = trim_trailing_whitespace(lexed.bytes, item_start, end);
    if item_start < item_end
        && let Some(item) = ByteRange::new(item_start, item_end)
    {
        items.push(item);
    }
    items
}

fn context_parameter_name(
    bytes: &[u8],
    item: ByteRange,
    colon: usize,
    budget: ParseBudget<'_>,
) -> Option<ByteRange> {
    let start = next_significant_index(bytes, item.start, budget)?;
    if start >= colon || !is_identifier_start_byte(*bytes.get(start)?) {
        return None;
    }

    let mut end = start + 1;
    while end < colon && is_identifier_byte(bytes[end]) {
        end += 1;
    }
    (next_significant_index(bytes, end, budget) == Some(colon))
        .then(|| ByteRange::new(start, end))
        .flatten()
}

fn has_context_type(bytes: &[u8], start: usize, end: usize, budget: ParseBudget<'_>) -> bool {
    next_significant_index(bytes, start, budget).is_some_and(|type_start| {
        type_start < end
            && (bytes[type_start] == b'@'
                || bytes[type_start] == b'('
                || is_identifier_start_byte(bytes[type_start]))
    })
}

fn smallest_enclosing_delimiter(
    lexed: &LexedKotlin<'_>,
    index: usize,
    kind: DelimiterKind,
) -> Option<ByteRange> {
    lexed
        .delimiters
        .iter()
        .take_while(|_| !lexed.budget.expired())
        .filter(|delimiter| {
            delimiter.kind == kind && delimiter.open < index && index < delimiter.close
        })
        .min_by_key(|delimiter| delimiter.close.saturating_sub(delimiter.open))
        .and_then(|delimiter| ByteRange::new(delimiter.open, delimiter.close + 1))
}

fn enclosing_class_or_object_body(lexed: &LexedKotlin<'_>, index: usize) -> Option<ByteRange> {
    let body = smallest_enclosing_delimiter(lexed, index, DelimiterKind::Brace)?;
    if !is_top_level_in_range(lexed, index, body.start + 1, body.end - 1) {
        return None;
    }

    let search_start = smallest_enclosing_delimiter(lexed, body.start, DelimiterKind::Brace)
        .map_or(0, |parent| parent.start + 1);
    lexed
        .token_starts
        .iter()
        .copied()
        .rev()
        .take_while(|_| !lexed.budget.expired())
        .filter(|token| search_start <= *token && *token < body.start)
        .filter(|token| is_top_level_in_range(lexed, *token, search_start, body.start))
        .find(|token| {
            starts_with_keyword(lexed.bytes, *token, b"class")
                || starts_with_keyword(lexed.bytes, *token, b"object")
        })
        .map(|_| body)
}

fn preceding_property_start(
    lexed: &LexedKotlin<'_>,
    class_body: ByteRange,
    field_start: usize,
) -> Option<usize> {
    let property_start = lexed
        .token_starts
        .iter()
        .copied()
        .rev()
        .take_while(|_| !lexed.budget.expired())
        .filter(|token| class_body.start < *token && *token < field_start)
        .filter(|token| {
            is_top_level_in_range(lexed, *token, class_body.start + 1, class_body.end - 1)
        })
        .find(|token| {
            starts_with_keyword(lexed.bytes, *token, b"val")
                || starts_with_keyword(lexed.bytes, *token, b"var")
        })?;
    if !lexed.bytes[property_start..field_start].contains(&b'\n')
        || find_top_level_byte(lexed, property_start, field_start, b'=').is_some()
        || find_top_level_byte(lexed, property_start, field_start, b';').is_some()
        || lexed
            .unbalanced_delimiters
            .iter()
            .any(|delimiter| property_start <= *delimiter && *delimiter < field_start)
    {
        return None;
    }

    Some(property_start)
}

fn has_safe_initializer_boundary(
    lexed: &LexedKotlin<'_>,
    initializer_start: usize,
    statement_end: usize,
) -> bool {
    if lexed
        .unbalanced_delimiters
        .iter()
        .any(|delimiter| initializer_start <= *delimiter && *delimiter < statement_end)
        || find_top_level_byte(lexed, initializer_start, statement_end, b';').is_some()
    {
        return false;
    }

    !lexed.delimiters.iter().any(|delimiter| {
        (initializer_start <= delimiter.open
            && delimiter.open < statement_end
            && statement_end <= delimiter.close)
            || (initializer_start <= delimiter.close
                && delimiter.close < statement_end
                && delimiter.open < initializer_start)
    })
}

fn lambda_initializer_body(lexed: &LexedKotlin<'_>, source_end: usize) -> Option<ByteRange> {
    let equal_index = find_lambda_initializer_equal(lexed, source_end)?;
    let body_start = lexed.next_significant_index(equal_index + 1)?;
    if lexed.bytes.get(body_start) != Some(&b'{') {
        return None;
    }
    let body_end = lexed.matching_delimiters.get(&body_start).copied()?;
    ByteRange::new(body_start, body_end + 1)
}

/// Find `=` after an annotated function type, including when assignment starts on a later line.
fn find_lambda_initializer_equal(lexed: &LexedKotlin<'_>, source_end: usize) -> Option<usize> {
    let mut index = source_end;
    loop {
        let next = lexed.next_significant_index(index)?;
        match lexed.bytes[next] {
            b'=' if lexed.bytes.get(next + 1) != Some(&b'=') => return Some(next),
            // Not a type continuation — declaration ended without an expression-body lambda.
            b'{' | b',' | b')' | b';' => return None,
            b'(' | b'[' | b'<' => {
                let close = lexed.matching_delimiters.get(&next).copied()?;
                index = close + 1;
            }
            b'?' | b'.' => index = next + 1,
            b'-' if lexed.bytes.get(next + 1) == Some(&b'>') => index = next + 2,
            byte if is_identifier_start_byte(byte) => {
                let mut end = next + 1;
                while end < lexed.bytes.len() && is_identifier_byte(lexed.bytes[end]) {
                    end += 1;
                }
                // A following member/top-level declaration is not a type continuation.
                if [
                    b"annotation".as_slice(),
                    b"class",
                    b"companion",
                    b"constructor",
                    b"enum",
                    b"fun",
                    b"import",
                    b"init",
                    b"interface",
                    b"object",
                    b"package",
                    b"typealias",
                    b"val",
                    b"var",
                ]
                .iter()
                .any(|keyword| starts_with_keyword(lexed.bytes, next, keyword))
                {
                    return None;
                }
                index = end;
            }
            _ => return None,
        }
    }
}

fn expression_end(lexed: &LexedKotlin<'_>, start: usize, limit: usize) -> usize {
    if let Some(close) = lexed.matching_delimiters.get(&start).copied()
        && close < limit
    {
        return close + 1;
    }

    let mut index = start;
    while index < limit && !lexed.budget.expired() {
        if let Some(close) = lexed.matching_delimiters.get(&index).copied()
            && close < limit
        {
            index = close + 1;
            continue;
        }
        if lexed.bytes[index] == b'\n' {
            break;
        }
        index += 1;
    }
    trim_trailing_whitespace(lexed.bytes, start, index)
}

fn line_end(bytes: &[u8], index: usize) -> usize {
    let mut cursor = index;
    while cursor < bytes.len() && bytes[cursor] != b'\n' {
        cursor += 1;
    }
    cursor
}

fn line_content_end(bytes: &[u8], index: usize) -> usize {
    let end = line_end(bytes, index);
    trim_trailing_whitespace(bytes, 0, end)
}

fn first_non_whitespace_on_line(bytes: &[u8], index: usize) -> usize {
    let mut cursor = index;
    while cursor > 0 && bytes[cursor - 1] != b'\n' {
        cursor -= 1;
    }
    skip_ascii_whitespace(bytes, cursor)
}

fn trim_trailing_whitespace(bytes: &[u8], start: usize, mut end: usize) -> usize {
    while end > start && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    end
}

fn is_annotation_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':')
}

fn is_identifier_start_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || !byte.is_ascii()
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

fn skip_ascii_whitespace(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    index
}

fn skip_line_comment(bytes: &[u8], mut index: usize, budget: ParseBudget<'_>) -> usize {
    let poll = budget.periodic();
    while index < bytes.len() && bytes[index] != b'\n' && !poll.expired() {
        index += 1;
    }
    index
}

fn skip_block_comment(bytes: &[u8], mut index: usize, budget: ParseBudget<'_>) -> usize {
    let mut depth = 1_u32;
    let poll = budget.periodic();
    while index < bytes.len() && !poll.expired() {
        match (bytes.get(index), bytes.get(index + 1)) {
            (Some(b'/'), Some(b'*')) => {
                depth = depth.saturating_add(1);
                index += 2;
            }
            (Some(b'*'), Some(b'/')) => {
                depth = depth.saturating_sub(1);
                index += 2;
                if depth == 0 {
                    break;
                }
            }
            _ => index += 1,
        }
    }
    index
}

fn skip_triple_quoted_string(bytes: &[u8], mut index: usize, budget: ParseBudget<'_>) -> usize {
    let poll = budget.periodic();
    while index + 2 < bytes.len() && !poll.expired() {
        if bytes[index] == b'"' && bytes[index + 1] == b'"' && bytes[index + 2] == b'"' {
            return index + 3;
        }
        index += 1;
    }
    bytes.len()
}

fn skip_quoted_literal(
    bytes: &[u8],
    mut index: usize,
    delimiter: u8,
    budget: ParseBudget<'_>,
) -> usize {
    let poll = budget.periodic();
    while index < bytes.len() && !poll.expired() {
        match bytes[index] {
            b'\\' => index = index.saturating_add(2),
            byte if byte == delimiter => return index + 1,
            _ => index += 1,
        }
    }
    bytes.len()
}

fn skip_backticked_identifier(bytes: &[u8], mut index: usize, budget: ParseBudget<'_>) -> usize {
    let poll = budget.periodic();
    while index < bytes.len() && !poll.expired() {
        if bytes[index] == b'`' {
            return index + 1;
        }
        index += 1;
    }
    bytes.len()
}

#[cfg(test)]
mod tests {
    use super::{
        ComponentScopePolicy, MAX_RECOVERY_ATTEMPTS, NormalizedKotlinSource, SyntaxFamily,
        normalize_kotlin_for_parse, recover_parse_passes, safe_recovery_boundaries,
    };
    use crate::kotlin_ast::{new_parser, parse_kotlin_file_permissive};

    #[test]
    fn clean_primary_tree_returns_one_fully_covered_pass() {
        let source = b"@Composable fun Chip() {}";
        let mut parser = new_parser().expect("Kotlin parser");
        let tree = parser.parse(source, None).expect("Kotlin parse");

        assert!(!tree.root_node().has_error());
        let recovery =
            recover_parse_passes(&mut parser, source, &tree, Default::default()).unwrap();

        assert_eq!(
            recovery.primary_clean,
            vec![super::ByteRange {
                start: 0,
                end: source.len()
            }]
        );
        assert!(recovery.recovered.is_empty());
        assert!(recovery.unresolved_problems.is_empty());
    }

    // (file, source, after_name)
    const FIXTURES: &[(&str, &str, &str)] = &[
        (
            "SuspendLambda.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/SuspendLambda.kt"),
            "AfterSuspendLambda",
        ),
        (
            "WhenGuard.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/WhenGuard.kt"),
            "AfterWhenGuard",
        ),
        (
            "WhenIfBody.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/WhenIfBody.kt"),
            "AfterWhenIfBody",
        ),
        (
            "AnnotatedFunctionType.kt",
            include_str!(
                "../tests/fixtures/kotlin-syntax/app/src/main/kotlin/AnnotatedFunctionType.kt"
            ),
            "AfterAnnotatedFunctionType",
        ),
        (
            "AnnotatedHigherOrderFunctionType.kt",
            include_str!(
                "../tests/fixtures/kotlin-syntax/app/src/main/kotlin/AnnotatedHigherOrderFunctionType.kt"
            ),
            "AfterAnnotatedHigherOrderFunctionType",
        ),
        (
            "ExplicitBackingField.kt",
            include_str!(
                "../tests/fixtures/kotlin-syntax/app/src/main/kotlin/ExplicitBackingField.kt"
            ),
            "AfterExplicitBackingField",
        ),
        (
            "ContextParameter.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/ContextParameter.kt"),
            "AfterContextParameter",
        ),
        (
            "ContextReceiver.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/ContextReceiver.kt"),
            "AfterContextReceiver",
        ),
        (
            "MemberSyntax.kt",
            include_str!("../tests/fixtures/kotlin-syntax/app/src/main/kotlin/MemberSyntax.kt"),
            "AfterMemberSyntax",
        ),
        (
            "WhenTrailingComma.kt",
            include_str!(
                "../tests/fixtures/kotlin-syntax/app/src/main/kotlin/WhenTrailingComma.kt"
            ),
            "AfterWhenTrailingComma",
        ),
        (
            "AnnotatedTypeArgument.kt",
            include_str!(
                "../tests/fixtures/kotlin-syntax/app/src/main/kotlin/AnnotatedTypeArgument.kt"
            ),
            "AfterAnnotatedTypeArgument",
        ),
    ];

    fn fixture_source(file: &str) -> &'static str {
        FIXTURES
            .iter()
            .find_map(|(name, source, _)| (*name == file).then_some(*source))
            .unwrap_or_else(|| panic!("missing fixture {file}"))
    }

    #[test]
    fn known_valid_syntax_fixtures_are_byte_preserving_and_sorted() {
        for &(file, source, _) in FIXTURES {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
            let tree = parse(&normalized);

            assert_eq!(normalized.bytes.len(), source.len(), "{file}");
            assert_eq!(
                newline_offsets(&normalized.bytes),
                newline_offsets(source.as_bytes()),
                "{file}"
            );
            assert!(
                !tree.root_node().has_error(),
                "{file} should parse cleanly after normalization:\n{}\n{}",
                String::from_utf8_lossy(&normalized.bytes),
                tree.root_node().to_sexp()
            );
            assert!(
                normalized
                    .regions
                    .windows(2)
                    .all(|pair| pair[0].source.start <= pair[1].source.start),
                "{file} regions should stay ordered"
            );
        }
    }

    #[test]
    fn permissive_parse_retains_original_source_and_after_function_locations() {
        let tempdir = tempfile::tempdir().expect("tempdir");

        for &(file, source, after_name) in FIXTURES {
            let path = tempdir.path().join(file);
            std::fs::write(&path, source).expect("write fixture");

            let mut parser = new_parser().expect("parser");
            let parsed =
                parse_kotlin_file_permissive(&mut parser, &path).expect("permissive parse");

            assert_eq!(parsed.source, source, "{file}");

            let after_name_start = source.find(after_name).expect("after function name");
            let expected_position = byte_line_column(source.as_bytes(), after_name_start);
            let after_node = find_function_name_node(
                parsed.primary_tree().root_node(),
                parsed.source.as_bytes(),
                after_name,
            )
            .unwrap_or_else(|| panic!("missing after function {file}"));

            assert_eq!(after_node.start_byte(), after_name_start, "{file}");
            assert_eq!(
                (
                    after_node.start_position().row + 1,
                    after_node.start_position().column + 1
                ),
                expected_position,
                "{file}"
            );
        }
    }

    #[test]
    fn trailing_comma_fixture_requires_no_known_region() {
        let normalized =
            normalize_kotlin_for_parse(fixture_source("WhenTrailingComma.kt"), Default::default())
                .unwrap();

        assert!(
            normalized.regions.is_empty(),
            "grammar already handles trailing-comma when entries"
        );
    }

    #[test]
    fn annotated_type_argument_preserves_its_type_and_masks_its_trailing_comma() {
        let source = fixture_source("AnnotatedTypeArgument.kt");
        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let annotation_start = source
            .find("@Serializable(with = ItemSerializer::class)")
            .expect("type-use annotation");
        let type_start = source
            .find("    Item,\n>")
            .expect("annotated type argument")
            + 4;
        let type_end = type_start + "Item".len();
        let trailing_comma = type_end;

        assert_eq!(
            &normalized.bytes[type_start..type_end],
            &source.as_bytes()[type_start..type_end]
        );
        assert_eq!(normalized.bytes[trailing_comma], b' ');
        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(
            normalized.regions[0],
            super::SyntaxRegion {
                source: super::ByteRange {
                    start: annotation_start,
                    end: trailing_comma + 1,
                },
                body: None,
                family: SyntaxFamily::AnnotatedTypeArgument,
                component_scope: ComponentScopePolicy::Exclude,
            }
        );
    }

    #[test]
    fn direct_outer_annotated_function_types_are_metadata_only() {
        for source in [
            "fun host(content: @Composable (onDone: () -> Unit) -> Unit) {}\n",
            "fun host(content: @Composable (() -> Unit) -> Unit) {}\n",
            "fun host(content: @Composable (onDone: () -> Unit, onCancel: () -> Unit) -> Unit) {}\n",
            "fun host(content: @Composable (onDone: (() -> Unit)?) -> Unit) {}\n",
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
            let tree = parse(&normalized);

            assert_eq!(normalized.bytes, source.as_bytes(), "{source}");
            assert_eq!(normalized.regions.len(), 1, "{source}");
            assert_eq!(
                normalized.regions[0].family,
                SyntaxFamily::AnnotatedFunctionType,
                "{source}"
            );
            assert_eq!(
                normalized.regions[0].component_scope,
                ComponentScopePolicy::Inherit,
                "{source}"
            );
            assert!(
                !tree.root_node().has_error(),
                "{}",
                tree.root_node().to_sexp()
            );
        }
    }

    #[test]
    fn direct_outer_annotated_lambda_keeps_composable_scope() {
        for source in [
            concat!(
                "val content: @Composable (onDone: () -> Unit) -> Unit = { onDone ->\n",
                "    PrimaryButton(onClick = onDone)\n",
                "}\n",
            ),
            concat!(
                "val content: @Composable (onDone: () -> Unit) -> Unit\n",
                "    = { onDone ->\n",
                "    PrimaryButton(onClick = onDone)\n",
                "}\n",
            ),
            concat!(
                "fun factory(): @Composable (onDone: () -> Unit) -> Unit\n",
                "    = { onDone ->\n",
                "    PrimaryButton(onClick = onDone)\n",
                "}\n",
            ),
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
            let tree = parse(&normalized);
            let body_start = source.find("{ onDone ->").expect("lambda body");
            let body_end = source.rfind('}').expect("lambda end") + 1;

            assert_eq!(normalized.bytes, source.as_bytes(), "{source}");
            assert_eq!(normalized.regions.len(), 1, "{source}");
            assert_eq!(
                normalized.regions[0].body,
                Some(super::ByteRange {
                    start: body_start,
                    end: body_end,
                }),
                "{source}"
            );
            assert_eq!(
                normalized.regions[0].component_scope,
                ComponentScopePolicy::ComposableLambda,
                "{source}"
            );
            assert!(
                !tree.root_node().has_error(),
                "{}",
                tree.root_node().to_sexp()
            );
        }
    }

    #[test]
    fn initializer_search_stops_at_following_declaration() {
        let source = concat!(
            "abstract val content: @Composable (onDone: () -> Unit) -> Unit\n",
            "val unrelated = { PrimaryButton(onClick = {}) }\n",
        );
        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(normalized.regions[0].body, None);
        assert_eq!(
            normalized.regions[0].component_scope,
            ComponentScopePolicy::Inherit
        );
    }

    #[test]
    fn nested_annotated_callback_keeps_outer_composable_lambda_scope() {
        let source = concat!(
            "val content: @Composable (child: @Composable () -> Unit) -> Unit = { child ->\n",
            "    PrimaryButton(onClick = {})\n",
            "    child()\n",
            "}\n",
        );
        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let body_start = source.find("{ child ->").expect("lambda body");
        let body_end = source.rfind('}').expect("lambda end") + 1;

        assert_eq!(normalized.bytes, source.as_bytes());
        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(
            normalized.regions[0].body,
            Some(super::ByteRange {
                start: body_start,
                end: body_end,
            })
        );
        assert_eq!(
            normalized.regions[0].component_scope,
            ComponentScopePolicy::ComposableLambda
        );
    }

    #[test]
    fn nested_wrapped_callback_keeps_outer_scope_and_inner_masks() {
        let source = concat!(
            "val content: @Composable (child: @Composable (() -> Unit)) -> Unit = { child ->\n",
            "    PrimaryButton(onClick = {})\n",
            "    child {}\n",
            "}\n",
        );
        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let tree = parse(&normalized);
        let body_start = source.find("{ child ->").expect("lambda body");
        let body_end = source.rfind('}').expect("lambda end") + 1;

        assert_eq!(
            String::from_utf8_lossy(&normalized.bytes),
            concat!(
                "val content: @Composable (child: @Composable  () -> Unit ) -> Unit = { child ->\n",
                "    PrimaryButton(onClick = {})\n",
                "    child {}\n",
                "}\n",
            )
        );
        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(
            normalized.regions[0].body,
            Some(super::ByteRange {
                start: body_start,
                end: body_end,
            })
        );
        assert_eq!(
            normalized.regions[0].component_scope,
            ComponentScopePolicy::ComposableLambda
        );
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
    }

    #[test]
    fn redundant_wrapper_annotated_function_type_still_masks_only_wrapper() {
        let source = "val content: @Composable (() -> Unit) = {}\n";
        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

        assert_ne!(normalized.bytes, source.as_bytes());
        assert_eq!(
            String::from_utf8_lossy(&normalized.bytes),
            "val content: @Composable  () -> Unit  = {}\n"
        );
        assert_eq!(normalized.regions.len(), 1);
    }

    #[test]
    fn explicit_backing_field_requires_class_property_and_balanced_initializer() {
        for source in [
            "field = MutableStateFlow(emptyList())\n",
            "class Holder {\n    field = MutableStateFlow(emptyList())\n}\n",
            "class Holder {\n    val state: StateFlow<Item>\n        field = MutableStateFlow(\n}\n",
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

            assert_eq!(normalized.bytes, source.as_bytes(), "{source}");
            assert!(normalized.regions.is_empty(), "{source}");
        }
    }

    #[test]
    fn known_syntax_text_inside_literals_and_comments_is_unchanged() {
        let source = r#"
val text = "suspend { FetchRepository() } @Composable (() -> Unit)"
val character = '@'
// context(itemScope: ItemScope)
/* when (item) { is Item if enabled -> Unit } */
"#;

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

        assert_eq!(normalized.bytes, source.as_bytes());
        assert!(normalized.regions.is_empty());
    }

    #[test]
    fn context_parameter_requires_a_plain_identifier_and_type() {
        for source in [
            "context(: ItemScope)\nfun Screen() = Unit\n",
            "context(itemScope:)\nfun Screen() = Unit\n",
            "context(itemScope.value: ItemScope)\nfun Screen() = Unit\n",
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

            assert_eq!(normalized.bytes, source.as_bytes(), "{source}");
            assert!(normalized.regions.is_empty(), "{source}");
        }
    }

    #[test]
    fn context_parameter_masks_only_the_identifier_and_colon() {
        let source = "context(itemScope /* preserved */ : ItemScope)\nfun Screen() = Unit\n";

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let comment_start = source.find("/* preserved */").expect("comment");
        let comment_end = comment_start + "/* preserved */".len();

        assert_eq!(
            &normalized.bytes[comment_start..comment_end],
            &source.as_bytes()[comment_start..comment_end]
        );
        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(normalized.regions[0].family, SyntaxFamily::ContextParameter);
    }

    #[test]
    fn annotated_type_argument_requires_a_following_type() {
        let source = "val items: List<@Serializable(with = ItemSerializer::class)>\n";

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

        assert_eq!(normalized.bytes, source.as_bytes());
        assert!(normalized.regions.is_empty());
    }

    #[test]
    fn context_receiver_fixture_records_region_without_masking() {
        let normalized =
            normalize_kotlin_for_parse(fixture_source("ContextReceiver.kt"), Default::default())
                .unwrap();

        assert!(
            normalized
                .regions
                .iter()
                .any(|region| region.family == SyntaxFamily::ContextReceiver),
            "legacy context receivers should still be recorded as known syntax"
        );
    }

    #[test]
    fn soft_keyword_function_name_parses_cleanly_after_normalization() {
        let source = "class Controller {\n    fun suspend() {}\n}\n";

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let tree = parse(&normalized);

        assert_eq!(normalized.bytes.len(), source.len());
        assert_eq!(
            newline_offsets(&normalized.bytes),
            newline_offsets(source.as_bytes())
        );
        assert_eq!(normalized.regions.len(), 1);
        assert_eq!(
            normalized.regions[0].family,
            SyntaxFamily::SoftKeywordFunctionName
        );
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
        let function_name = find_function_name_node(tree.root_node(), source.as_bytes(), "suspend")
            .expect("soft-keyword function name");
        assert_eq!(
            function_name
                .utf8_text(source.as_bytes())
                .expect("original function name"),
            "suspend"
        );
    }

    #[test]
    fn generic_and_extension_soft_keyword_function_names_parse_cleanly() {
        for source in [
            "class Controller {\n    fun <T> suspend(value: T): T = value\n}\n",
            "class Scope\nclass Controller {\n    fun Scope.suspend() = Unit\n}\n",
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
            let tree = parse(&normalized);

            assert_eq!(normalized.bytes.len(), source.len());
            assert_eq!(
                newline_offsets(&normalized.bytes),
                newline_offsets(source.as_bytes())
            );
            assert!(
                !tree.root_node().has_error(),
                "{}",
                tree.root_node().to_sexp()
            );
            assert!(
                normalized
                    .regions
                    .iter()
                    .any(|region| region.family == SyntaxFamily::SoftKeywordFunctionName),
                "{source}"
            );
        }
    }

    #[test]
    fn member_context_parameter_parses_cleanly_after_normalization() {
        let source = concat!(
            "class Scope\n",
            "class Container {\n",
            "    context(scope: Scope)\n",
            "    fun render() {}\n",
            "}\n",
        );

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let tree = parse(&normalized);

        assert_eq!(normalized.bytes.len(), source.len());
        assert_eq!(
            newline_offsets(&normalized.bytes),
            newline_offsets(source.as_bytes())
        );
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
        let clause_start = source.find("context(").expect("context clause");
        let clause_end = source[clause_start..]
            .find(')')
            .map(|offset| clause_start + offset + 1)
            .expect("context clause end");
        assert!(
            normalized.bytes[clause_start..clause_end]
                .iter()
                .all(|byte| *byte == b' ')
        );
    }

    #[test]
    fn interface_context_parameter_parses_cleanly_after_normalization() {
        let source = concat!(
            "class Scope\n",
            "interface Container {\n",
            "    context(scope: Scope)\n",
            "    fun render() {}\n",
            "}\n",
        );

        let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();
        let tree = parse(&normalized);

        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
    }

    #[test]
    fn suspend_modifiers_lambdas_and_calls_are_not_function_name_regions() {
        for source in [
            "suspend fun render() {}\n",
            "val loader = suspend {}\n",
            "fun render() { suspend() }\n",
            "fun render() = Scope.suspend()\n",
            "fun host(`fun`: Scope) = `fun`.suspend()\n",
            "fun host(λfun: Scope) = λfun.suspend()\n",
            "fun host(funλ: Scope) = funλ.suspend()\n",
        ] {
            let normalized = normalize_kotlin_for_parse(source, Default::default()).unwrap();

            assert!(
                normalized
                    .regions
                    .iter()
                    .all(|region| region.family != SyntaxFamily::SoftKeywordFunctionName),
                "{source}"
            );
        }
    }

    fn parse(normalized: &NormalizedKotlinSource) -> tree_sitter::Tree {
        let mut parser = new_parser().expect("parser");
        parser
            .parse(normalized.bytes.as_slice(), None)
            .expect("normalized parse")
    }

    fn newline_offsets(bytes: &[u8]) -> Vec<usize> {
        bytes
            .iter()
            .enumerate()
            .filter_map(|(index, byte)| (*byte == b'\n').then_some(index))
            .collect()
    }

    fn byte_line_column(bytes: &[u8], target: usize) -> (usize, usize) {
        let mut row = 1_usize;
        let mut column = 1_usize;
        for &byte in bytes.iter().take(target) {
            if byte == b'\n' {
                row += 1;
                column = 1;
            } else {
                column += 1;
            }
        }
        (row, column)
    }

    fn find_function_name_node<'a>(
        root: tree_sitter::Node<'a>,
        source: &[u8],
        expected: &str,
    ) -> Option<tree_sitter::Node<'a>> {
        let mut stack = vec![root];
        while let Some(node) = stack.pop() {
            if node.kind() == "function_declaration"
                && let Some(name) = node.child_by_field_name("name")
                && name.utf8_text(source).ok() == Some(expected)
            {
                return Some(name);
            }

            let mut cursor = node.walk();
            stack.extend(node.children(&mut cursor));
        }
        None
    }

    #[test]
    fn recovery_attempts_are_bounded_and_monotonic() {
        let mut source = String::from("import androidx.compose.runtime.Composable\n\n");
        for index in 0..80 {
            source.push_str(&format!("fun Broken{index}() = ()\n\n"));
            source.push_str("@Composable\n");
            source.push_str(&format!(
                "fun After{index}() {{ PrimaryButton(onClick = {{}}) }}\n\n"
            ));
        }

        let normalized = normalize_kotlin_for_parse(&source, Default::default()).unwrap();
        let mut parser = new_parser().expect("parser");
        let primary = parser
            .parse(normalized.bytes.as_slice(), None)
            .expect("primary tree");
        let recovery =
            recover_parse_passes(&mut parser, &normalized.bytes, &primary, Default::default())
                .unwrap();

        let mut prior_clean_start = 0usize;
        for pass in &recovery.recovered {
            let clean_start = pass
                .clean
                .iter()
                .map(|range| range.start)
                .min()
                .expect("recovered pass has clean ranges");
            assert!(
                clean_start > prior_clean_start,
                "accepted recovery passes must advance clean start ({clean_start} <= {prior_clean_start})"
            );
            prior_clean_start = clean_start;
        }
        assert!(
            recovery.recovered.len() <= MAX_RECOVERY_ATTEMPTS,
            "recovered passes exceed attempt cap: {}",
            recovery.recovered.len()
        );
        assert!(
            safe_recovery_boundaries(b"fun Broken() {", Default::default())
                .unwrap()
                .is_empty(),
            "unbalanced delimiters must not emit recovery boundaries"
        );
    }
}
