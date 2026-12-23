//! Python, and the files of a Python project. TOML, YAML, JSON, Markdown, HTML and the
//! web's languages come from the Web plugin.

use std::sync::Arc;

use daedalus_ui::platform::ext::{FileIcon, FileType, Language, Registry};

macro_rules! icon {
    ($name:literal) => {
        FileIcon {
            key: $name,
            light: include_bytes!(concat!("../assets/icons/", $name, ".svg")),
            dark: include_bytes!(concat!("../assets/icons/", $name, "_dark.svg")),
        }
    };
}

pub const EXTENSIONS: &[&str] = &["py", "pyi", "pyw"];

/// Files that are Python by their whole name.
const FILE_NAMES: &[&str] = &["SConstruct", "SConscript", "wscript", ".pythonrc", ".pythonstartup"];

const FOLDS: &[&str] = &[
    "class_definition",
    "function_definition",
    "decorated_definition",
    "if_statement",
    "elif_clause",
    "else_clause",
    "for_statement",
    "while_statement",
    "try_statement",
    "except_clause",
    "finally_clause",
    "with_statement",
    "match_statement",
    "case_clause",
    "dictionary",
    "list",
    "set",
    "tuple",
    "argument_list",
    "parameters",
    "list_comprehension",
    "dictionary_comprehension",
    "import_from_statement",
];

const WORDS: &[&str] = &[
    "False",
    "None",
    "True",
    "and",
    "as",
    "assert",
    "async",
    "await",
    "break",
    "class",
    "continue",
    "def",
    "del",
    "elif",
    "else",
    "except",
    "finally",
    "for",
    "from",
    "global",
    "if",
    "import",
    "in",
    "is",
    "lambda",
    "nonlocal",
    "not",
    "or",
    "pass",
    "raise",
    "return",
    "try",
    "while",
    "with",
    "yield",
    "match",
    "case",
    "type",
    "self",
    "cls",
    "print",
    "len",
    "range",
    "enumerate",
    "isinstance",
    "super",
    "dict",
    "list",
    "set",
    "tuple",
    "str",
    "int",
    "float",
    "bool",
    "bytes",
    "open",
    "sorted",
    "__init__",
    "__name__",
    "__main__",
    "dataclass",
    "property",
    "staticmethod",
    "classmethod",
];

/// The colours. Later patterns win on the same node, so the special ones come last.
const HIGHLIGHTS: &str = r##"
(identifier) @variable
((identifier) @type (#match? @type "^[A-Z][a-z]"))
((identifier) @constant (#match? @constant "^[A-Z][A-Z0-9_]+$"))

(attribute attribute: (identifier) @property)
(call function: (identifier) @function)
(call function: (attribute attribute: (identifier) @function))
((call function: (identifier) @type) (#match? @type "^[A-Z][a-z]"))

(function_definition name: (identifier) @function)
(class_definition name: (identifier) @type)
(type (identifier) @type)
(type (attribute attribute: (identifier) @type))
(generic_type (identifier) @type)
(class_definition superclasses: (argument_list (identifier) @type))

(parameters (identifier) @variable.parameter)
(default_parameter name: (identifier) @variable.parameter)
(typed_parameter (identifier) @variable.parameter)
(typed_default_parameter name: (identifier) @variable.parameter)
(lambda_parameters (identifier) @variable.parameter)
(list_splat_pattern (identifier) @variable.parameter)
(dictionary_splat_pattern (identifier) @variable.parameter)
(keyword_argument name: (identifier) @variable.parameter)

(decorator) @attribute
(decorator (identifier) @attribute)
(decorator (attribute attribute: (identifier) @attribute))
(decorator (call function: (identifier) @attribute))
(decorator (call function: (attribute attribute: (identifier) @attribute)))

((identifier) @variable.builtin (#match? @variable.builtin "^(self|cls)$"))
((call function: (identifier) @function.builtin)
 (#match? @function.builtin "^(abs|all|any|ascii|bin|bool|breakpoint|bytearray|bytes|callable|chr|classmethod|compile|complex|delattr|dict|dir|divmod|enumerate|eval|exec|filter|float|format|frozenset|getattr|globals|hasattr|hash|help|hex|id|input|int|isinstance|issubclass|iter|len|list|locals|map|max|memoryview|min|next|object|oct|open|ord|pow|print|property|range|repr|reversed|round|set|setattr|slice|sorted|staticmethod|str|sum|super|tuple|type|vars|zip|__import__)$"))
((identifier) @variable.builtin (#match? @variable.builtin "^__[a-z]+__$"))

[
  "as" "assert" "async" "await" "break" "class" "continue" "def" "del" "elif" "else" "except"
  "finally" "for" "from" "global" "if" "import" "lambda" "nonlocal" "pass" "raise" "return"
  "try" "while" "with" "yield" "match" "case" "and" "in" "is" "not" "or" "is not" "not in"
  "type" "print" "exec"
] @keyword

[(none) (true) (false)] @constant.builtin
[(integer) (float)] @number
(string) @string
(escape_sequence) @escape
(interpolation "{" @punctuation "}" @punctuation)
(interpolation (identifier) @variable)

["-" "-=" "!=" "*" "**" "**=" "*=" "/" "//" "//=" "/=" "&" "&=" "%" "%=" "^" "^=" "+" "->" "+="
 "<" "<<" "<<=" "<=" "<>" "=" ":=" "==" ">" ">=" ">>" ">>=" "|" "|=" "~" "@="] @operator
["," "." ":" ";"] @punctuation
["(" ")" "[" "]" "{" "}"] @punctuation

(comment) @comment
"##;

/// What Structure, the breadcrumbs and Go to Symbol show.
const OUTLINE: &str = r##"
(class_definition name: (identifier) @name) @class
(class_definition body: (block (function_definition name: (identifier) @name) @method))
(class_definition body: (block (decorated_definition definition: (function_definition name: (identifier) @name) @method)))
(module (function_definition name: (identifier) @name) @function)
(module (decorated_definition definition: (function_definition name: (identifier) @name) @function))
(function_definition body: (block (function_definition name: (identifier) @name) @function))
(module (expression_statement (assignment left: (identifier) @name) @variable))
(class_definition body: (block (expression_statement (assignment left: (identifier) @name) @field)))
"##;

/// The line without a comment at its end (a `#` outside strings).
fn code_of(line: &str) -> &str {
    let mut quote = None;
    let b = line.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q && (i == 0 || b[i - 1] != b'\\') => quote = None,
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'#') => return &line[..i],
            _ => {}
        }
    }
    line
}

/// After this line, the next one goes in a level: it ends with `:` (a block), or an
/// open bracket.
pub fn opens(line: &str) -> bool {
    let t = code_of(line).trim_end();
    t.ends_with(':') && !t.trim_start().starts_with("lambda") || t.ends_with(['(', '[', '{'])
}

pub fn python() -> Language {
    Language {
        id: "python",
        name: "Python",
        extensions: EXTENSIONS,
        file_names: FILE_NAMES,
        grammar: Some(tree_sitter_python::LANGUAGE.into()),
        highlights: HIGHLIGHTS.into(),
        outline: OUTLINE.into(),
        folds: FOLDS,
        line_comment: Some("#"),
        pairs: &[('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')],
        indent: 4,
        keywords: WORDS,
        icon: Some(icon!("python")),
        opens: Some(opens),
        ..Language::default()
    }
}

/// The icons New Project, run configurations and Structure name: Python's and its
/// files'.
pub fn add_icons() {
    // Not test, config or lock: the platform has its own by those names.
    for i in [icon!("python"), icon!("requirements")] {
        daedalus_ui::icons::add(i.key, i.light, i.dark);
    }
}

pub fn register(r: &mut Registry) {
    r.languages.push(Arc::new(python()));
    let named = |file_names: &'static [&'static str], icon: FileIcon| FileType {
        extensions: &[],
        file_names,
        patterns: &[],
        icon,
    };
    r.file_types.extend([
        FileType {
            extensions: &[],
            file_names: &["constraints.txt", "Pipfile"],
            patterns: &["requirements*"],
            icon: icon!("requirements"),
        },
        named(
            &["uv.lock", "poetry.lock", "Pipfile.lock", "pdm.lock", "pylock.toml"],
            icon!("lock"),
        ),
        FileType {
            extensions: &[],
            file_names: &["conftest.py"],
            patterns: &["test_*", "*_test.py"],
            icon: icon!("test"),
        },
        named(
            &[
                "pyproject.toml",
                "setup.cfg",
                "setup.py",
                "tox.ini",
                "noxfile.py",
                "pytest.ini",
                "mypy.ini",
                "ruff.toml",
                ".ruff.toml",
                "ty.toml",
                ".flake8",
                ".pylintrc",
                ".python-version",
                ".coveragerc",
                "manage.py",
                "MANIFEST.in",
            ],
            icon!("config"),
        ),
    ]);
}

#[cfg(test)]
mod tests {
    use daedalus_ui::platform::syntax::{ItemKind, Syntaxes, Token};
    use daedalus_ui::platform::text::Buffer;

    use super::*;

    fn syntaxes() -> Syntaxes {
        let mut r = Registry::default();
        register(&mut r);
        Syntaxes::new(&r)
    }

    fn token_of(s: &Syntaxes, text: &str, word: &str) -> Token {
        let b = Buffer::new(text);
        let y = s.parse("python", &b).expect("has a grammar");
        let at = text.find(word).expect("is there");
        let t = y.tokens(b.rope(), 0..text.len());
        t.iter().find(|t| t.0.contains(&at)).map(|t| t.1).expect("has a colour")
    }

    #[test]
    fn python_files_are_python() {
        let mut r = Registry::default();
        register(&mut r);
        for f in ["cart.py", "stubs.pyi", "gui.pyw", "SConstruct"] {
            assert_eq!(
                r.language_of(std::path::Path::new(f)).map(|l| l.id),
                Some("python"),
                "{f}"
            );
        }
        let icon = |f: &str| r.icon_of(std::path::Path::new(f)).map(|i| i.key);
        assert_eq!(icon("requirements-dev.txt"), Some("requirements"));
        assert_eq!(icon("test_cart.py"), Some("test"));
        assert_eq!(icon("uv.lock"), Some("lock"));
        assert_eq!(icon("pyproject.toml"), Some("config"));
        assert_eq!(icon("cart.py"), Some("python"));
    }

    #[test]
    fn every_query_fits_its_grammar() {
        assert_eq!(syntaxes().problems, Vec::<String>::new());
    }

    #[test]
    fn python_gets_its_colours() {
        let s = syntaxes();
        let code = "# Cart\nimport json\nMAX = 10\n\n@dataclass\nclass Cart(Base):\n    def add(self, item: Item, count=1) -> None:\n        print(f\"added {item}\")\n        self.items.append(item)\n        return None\n";
        assert_eq!(token_of(&s, code, "# Cart"), Token::Comment);
        assert_eq!(token_of(&s, code, "import"), Token::Keyword);
        assert_eq!(token_of(&s, code, "MAX"), Token::Constant);
        assert_eq!(token_of(&s, code, "10"), Token::Number);
        assert_eq!(token_of(&s, code, "dataclass"), Token::Attribute);
        assert_eq!(token_of(&s, code, "Base"), Token::Type);
        assert_eq!(token_of(&s, code, "add"), Token::Function);
        assert_eq!(token_of(&s, code, "self,"), Token::Keyword);
        assert_eq!(token_of(&s, code, "item:"), Token::Parameter);
        assert_eq!(token_of(&s, code, "Item"), Token::Type);
        assert_eq!(token_of(&s, code, "print"), Token::Function);
        assert_eq!(token_of(&s, code, "f\"added"), Token::String);
        assert_eq!(token_of(&s, code, "items"), Token::Property);
        assert_eq!(token_of(&s, code, "None\n"), Token::Keyword);
    }

    #[test]
    fn python_has_an_outline() {
        let s = syntaxes();
        let code = "TAX = 0.2\n\nclass Cart:\n    limit = 3\n\n    def total(self):\n        return 0\n\n    @property\n    def empty(self):\n        return True\n\n@cache\ndef load():\n    def inner():\n        pass\n";
        let b = Buffer::new(code);
        let items = s.parse("python", &b).expect("parses").outline(b.rope());
        let named = |n: &str| items.iter().find(|i| i.name == n).map(|i| i.kind);
        assert_eq!(named("TAX"), Some(ItemKind::Variable));
        assert_eq!(named("Cart"), Some(ItemKind::Class));
        assert_eq!(named("limit"), Some(ItemKind::Field));
        assert_eq!(named("total"), Some(ItemKind::Method));
        assert_eq!(named("empty"), Some(ItemKind::Method));
        assert_eq!(named("load"), Some(ItemKind::Function));
        assert_eq!(named("inner"), Some(ItemKind::Function));
        assert_eq!(items.iter().filter(|i| i.name == "total").count(), 1);
    }

    #[test]
    fn lines_that_open() {
        for l in [
            "def add(self):",
            "class Cart(Base):",
            "    if x:  # yes",
            "else:",
            "items = [",
            "call(",
        ] {
            assert!(opens(l), "{l}");
        }
        for l in ["x = 1", "return x", "s = 'a:'", "x = 1  # note:", "f = lambda: 1"] {
            assert!(!opens(l), "{l}");
        }
    }
}
