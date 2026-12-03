use std::path::PathBuf;

use anyhow::{bail, Result};

use super::Format;
use crate::model::Settings;

pub fn paths() -> Result<Vec<PathBuf>> {
    Ok(vec![super::xdg_config_dir().join("crush").join("crushrc")])
}

pub fn format(index: usize) -> Result<Format> {
    if index != 0 {
        bail!("Crush uses one crushrc file.");
    }
    Ok(Format::Text)
}

pub fn build(index: usize, original: Option<&[u8]>, settings: &Settings) -> Result<Vec<u8>> {
    format(index)?;
    for role in settings.roles.keys() {
        if role != "small" {
            bail!("Unsupported Crush model role: {role}. Only 'small' is supported.");
        }
    }

    let mut lines = vec![format!(
        "provider add evofast --type completions --base-url {} --api-key {}",
        quote(&settings.base_url),
        quote(&settings.api_key)
    )];
    for model in settings.selected_models() {
        let mut args = vec![
            format!("model add {}", quote(&format!("evofast/{}", model.id))),
            "--name".to_owned(),
            quote(model.name()),
        ];
        if let Some(context) = model.context_window {
            if context > 0 {
                args.push("--context-window".to_owned());
                args.push(context.to_string());
            }
        }
        if let Some(max) = model.max_output_tokens {
            if max > 0 {
                args.push("--default-max-tokens".to_owned());
                args.push(max.to_string());
            }
        }
        if let Some(modalities) = &model.input_modalities {
            if modalities
                .iter()
                .any(|value| value == "text" || value == "image")
            {
                args.push("--supports-images".to_owned());
                args.push(modalities.iter().any(|value| value == "image").to_string());
            }
        }
        lines.push(args.join(" "));
    }
    lines.push(format!(
        "model large {}",
        quote(&format!("evofast/{}", settings.model))
    ));
    if let Some(small) = settings.roles.get("small") {
        lines.push(format!(
            "model small {}",
            quote(&format!("evofast/{small}"))
        ));
    }

    let prior = original.unwrap_or_default();
    let mut output = prior.to_vec();
    if !output.is_empty() && !output.ends_with(b"\n") {
        output.push(b'\n');
    }
    output.extend_from_slice(lines.join("\n").as_bytes());
    output.push(b'\n');
    Ok(output)
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::test_settings;

    #[test]
    fn appends_provider_models_and_roles() {
        let mut settings = test_settings();
        settings.roles =
            std::collections::BTreeMap::from([("small".to_owned(), "claude-opus".to_owned())]);
        let output = build(0, None, &settings).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.contains("provider add evofast --type completions"));
        assert!(text.contains("--base-url 'https://cloud.evofast.net/v1'"));
        assert!(text.contains("model add 'evofast/gpt-5' --name 'gpt-5' --context-window 400000 --default-max-tokens 128000"));
        assert!(text.contains("model large 'evofast/gpt-5'"));
        assert!(text.contains("model small 'evofast/claude-opus'"));
    }

    #[test]
    fn preserves_existing_commands() {
        let original = b"provider add keep --type completions\n";
        let mut settings = test_settings();
        settings.roles.clear();
        let output = build(0, Some(original), &settings).unwrap();
        let text = String::from_utf8(output).unwrap();
        assert!(text.starts_with("provider add keep --type completions\n"));
        assert!(text.contains("provider add evofast"));
    }
}
