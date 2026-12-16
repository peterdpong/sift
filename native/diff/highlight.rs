//! Theme-independent captures using the public grammar registry.
use std::ops::Range;

use gpui::SharedString;
use gpui_kit::component::highlighter::LanguageRegistry;
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

pub(crate) struct CaptureHighlighter {
    config: Option<HighlightConfiguration>,
    names: Vec<SharedString>,
    highlighter: Highlighter,
}

impl CaptureHighlighter {
    pub fn new(language: &str) -> Self {
        let config = LanguageRegistry::singleton()
            .language(language)
            .and_then(|grammar| {
                // Patch hunks are independent fragments. Match the original diff
                // behavior by omitting injected languages and parsing each hunk afresh.
                HighlightConfiguration::new(
                    grammar.language?,
                    language,
                    &grammar.highlights,
                    "",
                    &grammar.locals,
                )
                .ok()
            });
        let mut names = Vec::new();
        let config = config.map(|mut config| {
            names = config
                .query
                .capture_names()
                .iter()
                .map(|name| SharedString::from((*name).to_owned()))
                .collect();
            config.configure(&names);
            config
        });
        Self {
            config,
            names,
            highlighter: Highlighter::new(),
        }
    }

    pub fn capture_names(&mut self, text: &str) -> Vec<(Range<usize>, SharedString)> {
        let Some(config) = &self.config else {
            return Vec::new();
        };
        let Ok(events) = self
            .highlighter
            .highlight(config, text.as_bytes(), None, |_| None)
        else {
            return Vec::new();
        };
        let mut stack = Vec::new();
        let mut captures = Vec::new();
        for event in events {
            match event {
                Ok(HighlightEvent::HighlightStart(highlight)) => stack.push(highlight.0),
                Ok(HighlightEvent::HighlightEnd) => {
                    stack.pop();
                }
                Ok(HighlightEvent::Source { start, end }) => {
                    if let Some(name) = stack.last().and_then(|ix| self.names.get(*ix)) {
                        captures.push((start..end, name.clone()));
                    }
                }
                Err(_) => break,
            }
        }
        captures
    }
}

/// Highlight a slice of lines using the grammar inferred from `path`'s extension.
pub(crate) fn highlight_path_lines(
    path: &str,
    lines: &[&str],
) -> Vec<Vec<(Range<usize>, SharedString)>> {
    if lines.is_empty() {
        return Vec::new();
    }
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    if ext.is_empty() {
        return vec![Vec::new(); lines.len()];
    }
    let lang = super::language::language_name(ext);
    let mut highlighter = CaptureHighlighter::new(&lang);
    let mut joined = String::new();
    let mut offsets = Vec::with_capacity(lines.len());
    for line in lines {
        let start = joined.len();
        joined.push_str(line);
        let end = joined.len();
        offsets.push((start, end));
        joined.push('\n');
    }
    let captures = highlighter.capture_names(&joined);
    let mut per_line = vec![Vec::new(); lines.len()];
    if captures.is_empty() {
        return per_line;
    }
    let mut line_idx = 0usize;
    for (range, name) in captures {
        while line_idx < offsets.len() && offsets[line_idx].1 <= range.start {
            line_idx += 1;
        }
        let mut cursor = line_idx;
        while cursor < offsets.len() && offsets[cursor].0 < range.end {
            let (ls, le) = offsets[cursor];
            let s = range.start.max(ls) - ls;
            let e = range.end.min(le) - ls;
            if s < e {
                per_line[cursor].push((s..e, name.clone()));
            }
            if range.end <= le {
                break;
            }
            cursor += 1;
        }
    }
    per_line
}
