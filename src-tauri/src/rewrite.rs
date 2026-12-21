//! Text -> text through the local LLM: styles, free instructions, model choice.

use crate::llm::{self, rewrite_prompt};
use crate::{i18n, AppState};
use anyhow::{anyhow, bail, Result};
use std::path::PathBuf;

/// What rewrites with catalog model `id`. A custom model file in Settings replaces any of them.
pub fn source(state: &AppState, id: &str) -> Option<llm::Source> {
    let custom = state
        .settings
        .read()
        .llm_model_path
        .clone()
        .map(PathBuf::from);
    custom
        .filter(|p| p.is_file())
        .map(llm::Source::plain)
        .or_else(|| state.models.llm(id))
}

/// Source of the rewrite model chosen in Settings. None: not installed.
pub fn selected(state: &AppState) -> Option<llm::Source> {
    source(state, &selected_id(state))
}

fn selected_id(state: &AppState) -> String {
    state.settings.read().llm_model.clone()
}

/// Instruction of a style. Empty: the style leaves text as it is.
pub fn style_prompt(state: &AppState, style_id: &str) -> String {
    let prompt: String = state
        .db
        .with(|c| {
            c.query_row("SELECT prompt FROM styles WHERE id = ?1", [style_id], |r| {
                r.get(0)
            })
        })
        .unwrap_or_default();
    prompt.trim().to_string()
}

/// Applies a style with the selected model. Styles with an empty prompt (Raw) return the text
/// unchanged and never call `on_start`; others call it once before the LLM runs.
pub fn restyle(
    state: &AppState,
    style_id: &str,
    text: &str,
    on_start: impl FnOnce(),
) -> Result<String> {
    let prompt = style_prompt(state, style_id);
    if prompt.is_empty() {
        return Ok(text.to_string());
    }
    on_start();
    rewrite(state, &selected_id(state), &prompt, text, &mut |_| {})
}

/// Rewrites `text` as `instruction` says, with catalog model `model`. `on_text` sees the result grow.
pub fn rewrite(
    state: &AppState,
    model: &str,
    instruction: &str,
    text: &str,
    on_text: &mut dyn FnMut(&str),
) -> Result<String> {
    let source = source(state, model).ok_or_else(|| anyhow!(i18n::llm_missing()))?;
    let max_tokens = (text.split_whitespace().count() * 3 + 64).min(2048);
    let prompt = rewrite_prompt(instruction, text);
    let out = state
        .llm
        .generate_streaming(&source, &prompt, max_tokens, on_text)?;
    if out.is_empty() {
        bail!(i18n::llm_empty());
    }
    // The prompt forbids translating. When the model does it anyway the result is unusable.
    if let (Some(from), Some(to)) = (llm::language(text), llm::language(&out)) {
        if from != to {
            bail!(i18n::rewrite_translated(to, from));
        }
    }
    Ok(out)
}
