//! The description of a form: what it is right now. Built afresh from the app's state each time;
//! it holds nothing the user typed.

/// A field's name inside its form; the input keeps what the user did to it under this name.
pub type Key = &'static str;

/// A piece of an option's label. A flagged part is drawn in the flagged style (review shows the
/// parts of a candidate that differ from what was wanted).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The text.
    pub text: String,
    /// Whether it is drawn flagged.
    pub flagged: bool,
}

impl Part {
    /// A plain part.
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            flagged: false,
        }
    }

    /// A flagged part.
    #[must_use]
    pub fn flagged(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            flagged: true,
        }
    }
}

/// One option of a dropdown, radio group, tick list or list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Stable id: what the input's choices and ticks refer to. A label does not have to be.
    pub id: String,
    /// The label, in parts; drawn joined with ` · `, and what typing filters on.
    pub parts: Vec<Part>,
    /// Secondary text drawn after the label (`2,117 songs`, `12.3 GB free`); not filtered on.
    pub detail: String,
}

impl Choice {
    /// An option with a plain label.
    #[must_use]
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::from_parts(id, vec![Part::plain(label)])
    }

    /// An option whose label has several parts.
    #[must_use]
    pub fn from_parts(id: impl Into<String>, parts: Vec<Part>) -> Self {
        Self {
            id: id.into(),
            parts,
            detail: String::new(),
        }
    }

    /// The same option with secondary text.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// The label as one string: the parts joined with ` · `.
    #[must_use]
    pub fn label(&self) -> String {
        let texts: Vec<&str> = self.parts.iter().map(|part| part.text.as_str()).collect();
        texts.join(" · ")
    }
}

/// What a field is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Folder,
    Dropdown,
    Radio,
    Ticks,
    List,
    Toggle,
}

/// One field of a description. Build it with a constructor and chain the settings.
#[derive(Debug, Clone)]
pub struct Field {
    pub key: Key,
    pub label: String,
    pub kind: Kind,
    pub placeholder: String,
    pub message: Option<String>,
    pub options: Vec<Choice>,
    pub empty: String,
}

impl Field {
    fn new(key: Key, label: impl Into<String>, kind: Kind) -> Self {
        Self {
            key,
            label: label.into(),
            kind,
            placeholder: String::new(),
            message: None,
            options: Vec::new(),
            empty: String::new(),
        }
    }

    /// A text field.
    #[must_use]
    pub fn text(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Text)
    }

    /// A dropdown: shows its value; Enter, Space or a click opens the options.
    #[must_use]
    pub fn dropdown(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Dropdown)
    }

    /// A radio group: every option visible at once; Up and Down move and choose.
    #[must_use]
    pub fn radio(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Radio)
    }

    /// A tick list: a filter box above [`crate::LIST_ROWS`] rows, Space ticks, and a line says
    /// how many of how many are ticked.
    #[must_use]
    pub fn ticks(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Ticks)
    }

    /// A filterable list whose rows are activated, not ticked (Review's list of held songs).
    #[must_use]
    pub fn list(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::List)
    }

    /// A toggle.
    #[must_use]
    pub fn toggle(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Toggle)
    }

    /// A folder field: a text field plus a Browse action that opens the folder browser.
    #[must_use]
    pub fn folder(key: Key, label: impl Into<String>) -> Self {
        Self::new(key, label, Kind::Folder)
    }

    /// Text and folder fields: what is shown while empty.
    #[must_use]
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// Text and folder fields: the message drawn under the field because its value is not
    /// acceptable. The description decides; the kit only draws it.
    #[must_use]
    pub fn message(mut self, text: impl Into<String>) -> Self {
        self.message = Some(text.into());
        self
    }

    /// The options of a dropdown, radio group, tick list or list.
    #[must_use]
    pub fn options(mut self, options: Vec<Choice>) -> Self {
        self.options = options;
        self
    }

    /// Dropdowns, radio groups and lists: what is shown when there are no options.
    #[must_use]
    pub fn when_empty(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// The field's key.
    #[must_use]
    pub fn key(&self) -> Key {
        self.key
    }
}

/// What a form is right now. The app builds it afresh from its state each time it draws or
/// feeds an event.
#[derive(Debug, Clone)]
pub struct Description {
    pub title: String,
    pub fields: Vec<Field>,
    pub notes: Vec<String>,
    pub summary: Option<String>,
    pub missing: Vec<String>,
    pub busy: Option<String>,
    pub can_continue: bool,
    pub primary: String,
    pub list_rows: u16,
}

impl Description {
    /// A description with a title, no fields, the primary button `Continue`, and nothing in the
    /// way of continuing.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            fields: Vec::new(),
            notes: Vec::new(),
            summary: None,
            missing: Vec::new(),
            busy: None,
            can_continue: true,
            primary: "Continue".to_owned(),
            list_rows: crate::LIST_ROWS,
        }
    }

    /// Add a field after the others.
    #[must_use]
    pub fn field(mut self, field: Field) -> Self {
        self.fields.push(field);
        self
    }

    /// Plain lines shown under the title.
    #[must_use]
    pub fn notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }

    /// The summary line, drawn above what is missing.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// What stands in the way of continuing, in plain words, one line each.
    #[must_use]
    pub fn missing(mut self, missing: Vec<String>) -> Self {
        self.missing = missing;
        self
    }

    /// What the app is doing for the form right now: drawn with a spinner instead of the
    /// summary.
    #[must_use]
    pub fn busy(mut self, busy: impl Into<String>) -> Self {
        self.busy = Some(busy.into());
        self
    }

    /// Whether Enter may continue. The app decides; the default is yes.
    #[must_use]
    pub fn may_continue(mut self, yes: bool) -> Self {
        self.can_continue = yes;
        self
    }

    /// Rows each tick list and list shows at once (at least one); [`crate::LIST_ROWS`] unless
    /// the app gives more, as a tall terminal has room for.
    #[must_use]
    pub fn list_rows(mut self, rows: u16) -> Self {
        self.list_rows = rows.max(1);
        self
    }

    /// The primary button's word (`Continue`, `Start`, `Apply 3 chosen`).
    #[must_use]
    pub fn primary(mut self, word: impl Into<String>) -> Self {
        self.primary = word.into();
        self
    }
}
