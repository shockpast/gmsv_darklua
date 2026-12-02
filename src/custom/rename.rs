use core::fmt;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use darklua_core::{
    nodes::{Block, Expression, FunctionAssignment, Identifier, TypeField},
    process::{
        NodeProcessor, NodeVisitor, Scope, ScopeVisitor, processors::CollectGlobalsProcessor,
    },
    rules::{
        Context, FlawlessRule, RuleConfiguration, RuleConfigurationError, RuleMetadata,
        RuleProperties, RulePropertyValue,
    },
};

pub const CUSTOM_RENAME_RULE_NAME: &str = "custom_rename_variables";

const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
const KEYWORDS: [&str; 21] = [
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

pub type NameFn = Arc<dyn Fn(&str, usize) -> String + Send + Sync>;

#[derive(Clone)]
pub enum RenameStrategy {
    /// a, b, c, ... z, A, ... Z, aa, bb, ...
    Short,
    /// <prefix>0, <prefix>1, <prefix>2, ... (by default prefix is 'v')
    Numbered(String),
    /// __, ___, ____, ...
    Underscores,
    /// original name + numeric suffix: var_1, var_2, var_3, ...
    KeepOriginal,
    /// anything you want
    Custom(NameFn),
}

impl fmt::Debug for RenameStrategy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short => write!(f, "Short"),
            Self::Numbered(p) => write!(f, "Numbered({p:?})"),
            Self::Underscores => write!(f, "Underscores"),
            Self::KeepOriginal => write!(f, "KeepOriginal"),
            Self::Custom(_) => write!(f, "Custom(..)"),
        }
    }
}

fn base_n(mut n: usize, alphabet: &[u8]) -> String {
    let base = alphabet.len();
    let mut out = Vec::new();

    loop {
        out.push(alphabet[n % base]);
        n /= base;

        if n == 0 {
            break;
        }

        // bijective numeration: z -> aa instead of z -> ba
        n -= 1;
    }

    out.reverse();
    String::from_utf8(out).unwrap()
}

impl RenameStrategy {
    fn candidate(&self, original: &str, attempt: usize) -> String {
        match self {
            Self::Short => base_n(attempt, LETTERS),
            Self::Numbered(prefix) => format!("{prefix}{attempt}"),
            Self::Underscores => "_".repeat(attempt + 1),
            Self::KeepOriginal if attempt == 0 => original.to_owned(),
            Self::KeepOriginal => format!("{original}_{attempt}"),
            Self::Custom(f) => f(original, attempt),
        }
    }
}

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();

    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !KEYWORDS.contains(&name)
}

#[derive(Debug)]
pub struct CustomRename {
    metadata: RuleMetadata,
    strategy: RenameStrategy,
    include_functions: bool,
    extra_globals: Vec<String>,
}

impl Default for CustomRename {
    fn default() -> Self {
        Self::new(RenameStrategy::Short)
    }
}

impl CustomRename {
    pub fn new(strategy: RenameStrategy) -> Self {
        Self {
            metadata: RuleMetadata::default(),
            strategy,
            include_functions: true,
            extra_globals: Vec::new(),
        }
    }

    /// Names that must never be produced (e.g. globals your runtime provides).
    pub fn with_globals(mut self, globals: impl IntoIterator<Item = String>) -> Self {
        self.extra_globals.extend(globals);
        self
    }

    pub fn keep_function_names(mut self) -> Self {
        self.include_functions = false;
        self
    }
}

struct Renamer {
    strategy: RenameStrategy,
    include_functions: bool,
    /// one map per lexical scope: original -> new
    scopes: Vec<HashMap<String, String>>,
    /// names we can never hand out
    forbidden: HashSet<String>,
    /// every name already handed out: each declaration gets a unique name,
    /// so there can be no accidental shadowing
    used: HashSet<String>,
}

impl Renamer {
    fn new(strategy: RenameStrategy, include_functions: bool, forbidden: HashSet<String>) -> Self {
        let mut forbidden = forbidden;
        forbidden.insert("self".to_owned());
        Self {
            strategy,
            include_functions,
            scopes: Vec::new(),
            forbidden,
            used: HashSet::new(),
        }
    }

    fn map(&mut self, original: &str, renamed: &str) {
        if self.scopes.is_empty() {
            self.scopes.push(HashMap::new());
        }
        self.scopes
            .last_mut()
            .unwrap()
            .insert(original.to_owned(), renamed.to_owned());
    }

    fn lookup(&self, original: &str) -> Option<&String> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(original))
    }

    fn fresh_name(&mut self, original: &str) -> String {
        for attempt in 0.. {
            let candidate = self.strategy.candidate(original, attempt);
            if is_valid_identifier(&candidate)
                && !self.forbidden.contains(&candidate)
                && !self.used.contains(&candidate)
            {
                self.used.insert(candidate.clone());
                return candidate;
            }
        }
        unreachable!()
    }

    fn rename_declaration(&mut self, name: &mut String) {
        let original = std::mem::take(name);
        let renamed = self.fresh_name(&original);
        self.map(&original, &renamed);
        *name = renamed;
    }
}

impl Scope for Renamer {
    fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }
    fn pop(&mut self) {
        self.scopes.pop();
    }
    fn insert(&mut self, identifier: &mut String) {
        self.rename_declaration(identifier);
    }
    fn insert_self(&mut self) {
        self.map("self", "self");
    }
    fn insert_local(&mut self, identifier: &mut String, _value: Option<&mut Expression>) {
        self.rename_declaration(identifier);
    }
    fn insert_local_function(&mut self, function: &mut FunctionAssignment) {
        if self.include_functions {
            self.rename_declaration(function.mutate_identifier().mutate_name());
        } else {
            let name = function.mutate_identifier().get_name().clone();
            // reserve it so no generated name can collide with it
            self.used.insert(name.clone());
            self.map(&name, &name);
        }
    }
}

impl NodeProcessor for Renamer {
    fn process_variable_expression(&mut self, variable: &mut Identifier) {
        if let Some(new_name) = self.lookup(variable.get_name()).cloned() {
            variable.set_name(new_name);
        }
    }

    fn process_type_field(&mut self, type_field: &mut TypeField) {
        let namespace = type_field.get_namespace().get_name().clone();
        if let Some(new_name) = self.lookup(&namespace).cloned() {
            type_field.mutate_namespace().set_name(new_name);
        }
    }
}

impl FlawlessRule for CustomRename {
    fn flawless_process(&self, block: &mut Block, _: &Context) {
        // 1. find globals used by the file: we must never generate those names
        let mut globals = CollectGlobalsProcessor::default();
        ScopeVisitor::visit_block(block, &mut globals);

        let mut forbidden: HashSet<String> = globals.into_globals().collect();
        forbidden.extend(self.extra_globals.iter().cloned());

        // 2. rename
        let mut renamer = Renamer::new(self.strategy.clone(), self.include_functions, forbidden);
        ScopeVisitor::visit_block(block, &mut renamer);
    }
}

impl RuleConfiguration for CustomRename {
    // Only used if you load a rule from a config object; custom rules are
    // normally constructed in code, so this just supports the built-in strategies.
    fn configure(&mut self, properties: RuleProperties) -> Result<(), RuleConfigurationError> {
        let mut prefix = "_v".to_owned();
        let mut strategy: Option<String> = None;

        for (key, value) in properties {
            match (key.as_str(), value) {
                ("strategy", RulePropertyValue::String(s)) => strategy = Some(s),
                ("prefix", RulePropertyValue::String(s)) => prefix = s,
                ("include_functions", RulePropertyValue::Boolean(b)) => self.include_functions = b,
                (_, _) => return Err(RuleConfigurationError::UnexpectedProperty(key)),
            }
        }

        if let Some(name) = strategy {
            self.strategy = match name.as_str() {
                "short" => RenameStrategy::Short,
                "numbered" => RenameStrategy::Numbered(prefix),
                "underscores" => RenameStrategy::Underscores,
                "keep_original" => RenameStrategy::KeepOriginal,
                _ => return Err(RuleConfigurationError::UnexpectedProperty(name)),
            };
        }
        Ok(())
    }

    fn get_name(&self) -> &'static str {
        CUSTOM_RENAME_RULE_NAME
    }

    fn serialize_to_properties(&self) -> RuleProperties {
        RuleProperties::new()
    }

    fn set_metadata(&mut self, metadata: RuleMetadata) {
        self.metadata = metadata;
    }

    fn metadata(&self) -> &RuleMetadata {
        &self.metadata
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use darklua_core::{Configuration, Options, Resources, rules::Rule};
    use std::path::Path;

    fn run(rule: CustomRename, code: &str) -> String {
        let resources = Resources::from_memory();
        resources.write("src/main.lua", code).unwrap();
        let rule: Box<dyn Rule> = Box::new(rule);
        darklua_core::process(
            &resources,
            Options::new(Path::new("src"))
                .with_configuration(Configuration::empty().with_rule(rule)),
        )
        .expect("process failed");
        resources.get("src/main.lua").unwrap()
    }

    const CODE: &str =
        "local count = 1\nlocal function add(n) return n + count end\nprint(add(count), a, b)";

    #[test]
    fn short_avoids_globals() {
        // `a` and `b` are globals here, so they must not be generated
        let out = run(CustomRename::new(RenameStrategy::Short), CODE);
        println!("{out}");
        assert!(out.contains("print("));
        assert!(!out.contains("local a") && !out.contains("local b"));
    }

    #[test]
    fn numbered() {
        let out = run(
            CustomRename::new(RenameStrategy::Numbered("_v".into())),
            CODE,
        );
        println!("{out}");
        assert!(out.contains("_v0"));
    }

    #[test]
    fn underscores() {
        println!(
            "{}",
            run(CustomRename::new(RenameStrategy::Underscores), CODE)
        );
    }

    #[test]
    fn custom_closure_and_keep_functions() {
        let strat =
            RenameStrategy::Custom(Arc::new(|orig, n| format!("{}_x{n}", orig.to_uppercase())));
        let out = run(CustomRename::new(strat).keep_function_names(), CODE);
        println!("{out}");
        assert!(out.contains("function add"));
        assert!(out.contains("COUNT_x0"));
    }

    #[test]
    fn shadowing_is_preserved() {
        let out = run(
            CustomRename::new(RenameStrategy::Short),
            "local x = 1\ndo local x = 2 print(x) end\nprint(x)",
        );
        println!("{out}");
    }
}
