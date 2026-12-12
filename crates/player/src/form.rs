fn escape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// Bedrock Menu (Simple) form with clickable buttons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuForm {
    pub title: String,
    pub body: String,
    pub buttons: Vec<String>,
}

impl MenuForm {
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            buttons: Vec::new(),
        }
    }

    pub fn button(mut self, label: impl Into<String>) -> Self {
        self.buttons.push(label.into());
        self
    }

    pub fn to_json(&self) -> String {
        let btns: Vec<String> = self
            .buttons
            .iter()
            .map(|b| format!("{{\"text\":\"{}\"}}", escape_json(b)))
            .collect();
        format!(
            "{{\"type\":\"form\",\"title\":\"{}\",\"content\":\"{}\",\"buttons\":[{}]}}",
            escape_json(&self.title),
            escape_json(&self.body),
            btns.join(",")
        )
    }

    /// Parses a Bedrock client response payload (`"0"`, `"1"`, or `"null"`).
    pub fn parse_response(raw: &str) -> Option<usize> {
        let trimmed = raw.trim();
        if trimmed == "null" || trimmed.is_empty() {
            return None;
        }
        trimmed.parse::<usize>().ok()
    }
}

/// Bedrock Modal (Yes/No) confirmation form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalForm {
    pub title: String,
    pub body: String,
    pub button1: String,
    pub button2: String,
}

impl ModalForm {
    pub fn new(
        title: impl Into<String>,
        body: impl Into<String>,
        button1: impl Into<String>,
        button2: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            button1: button1.into(),
            button2: button2.into(),
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"type\":\"modal\",\"title\":\"{}\",\"content\":\"{}\",\"button1\":\"{}\",\"button2\":\"{}\"}}",
            escape_json(&self.title),
            escape_json(&self.body),
            escape_json(&self.button1),
            escape_json(&self.button2)
        )
    }

    pub fn parse_response(raw: &str) -> Option<bool> {
        match raw.trim() {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        }
    }
}

/// Custom form UI elements.
#[derive(Debug, Clone, PartialEq)]
pub enum FormElement {
    Label(String),
    Input {
        text: String,
        placeholder: String,
        default: String,
    },
    Toggle {
        text: String,
        default: bool,
    },
    Slider {
        text: String,
        min: f32,
        max: f32,
        step: f32,
        default: f32,
    },
    Dropdown {
        text: String,
        options: Vec<String>,
        default: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct CustomForm {
    pub title: String,
    pub elements: Vec<FormElement>,
}

impl CustomForm {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            elements: Vec::new(),
        }
    }

    pub fn element(mut self, el: FormElement) -> Self {
        self.elements.push(el);
        self
    }

    pub fn to_json(&self) -> String {
        let items: Vec<String> = self
            .elements
            .iter()
            .map(|el| match el {
                FormElement::Label(t) => {
                    format!("{{\"type\":\"label\",\"text\":\"{}\"}}", escape_json(t))
                }
                FormElement::Input {
                    text,
                    placeholder,
                    default,
                } => format!(
                    "{{\"type\":\"input\",\"text\":\"{}\",\"placeholder\":\"{}\",\"default\":\"{}\"}}",
                    escape_json(text),
                    escape_json(placeholder),
                    escape_json(default)
                ),
                FormElement::Toggle { text, default } => format!(
                    "{{\"type\":\"toggle\",\"text\":\"{}\",\"default\":{}}}",
                    escape_json(text),
                    default
                ),
                FormElement::Slider {
                    text,
                    min,
                    max,
                    step,
                    default,
                } => format!(
                    "{{\"type\":\"slider\",\"text\":\"{}\",\"min\":{},\"max\":{},\"step\":{},\"default\":{}}}",
                    escape_json(text),
                    min,
                    max,
                    step,
                    default
                ),
                FormElement::Dropdown {
                    text,
                    options,
                    default,
                } => {
                    let opts: Vec<String> = options
                        .iter()
                        .map(|o| format!("\"{}\"", escape_json(o)))
                        .collect();
                    format!(
                        "{{\"type\":\"dropdown\",\"text\":\"{}\",\"options\":[{}],\"default\":{}}}",
                        escape_json(text),
                        opts.join(","),
                        default
                    )
                }
            })
            .collect();
        format!(
            "{{\"type\":\"custom_form\",\"title\":\"{}\",\"content\":[{}]}}",
            escape_json(&self.title),
            items.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_menu_modal_and_custom_forms_and_parses_responses() {
        let menu = MenuForm::new("Warp Menu", "Pick destination")
            .button("Spawn")
            .button("Arena");
        let j = menu.to_json();
        assert!(j.contains("\"type\":\"form\""));
        assert!(j.contains("\"Spawn\""));
        assert_eq!(MenuForm::parse_response("1\n"), Some(1));
        assert_eq!(MenuForm::parse_response("null"), None);

        let modal = ModalForm::new("Confirm", "Delete plot?", "Yes", "No");
        assert!(modal.to_json().contains("\"type\":\"modal\""));
        assert_eq!(ModalForm::parse_response("true"), Some(true));

        let custom = CustomForm::new("Settings")
            .element(FormElement::Toggle {
                text: "PvP".to_string(),
                default: true,
            })
            .element(FormElement::Slider {
                text: "Radius".to_string(),
                min: 1.0,
                max: 8.0,
                step: 1.0,
                default: 4.0,
            });
        assert!(custom.to_json().contains("\"type\":\"custom_form\""));
    }
}
