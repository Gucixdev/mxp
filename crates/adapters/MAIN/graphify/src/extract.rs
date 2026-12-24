//! One pass over a tree-sitter tree: symbols (with their parent), raw references (calls, extends, implements)
//! and imports. Names are resolved to nodes later, in SQL (index.rs), once every file is known.

use tree_sitter::{Node, Parser};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Rust,
    Python,
    Js,
    Ts,
    Tsx,
    Go,
    C,
    Cpp,
    Java,
    Bash,
    Cs,
    Ruby,
    Php,
    Kotlin,
    Lua,
    Gd,
    Swift,
    Scala,
    Zig,
    Elixir,
    Dart,
    Haskell,
    Ocaml,
    Julia,
    R,
    Hcl,
    Nix,
    Erlang,
    Powershell,
    Objc,
    Proto,
    Sql,
    Markdown,
    Ada,
    Cmake,
    Lisp,
    Crystal,
    Css,
    Cuda,
    D,
    Elisp,
    Elm,
    Fish,
    Fortran,
    Fsharp,
    Gleam,
    Glsl,
    Graphql,
    Groovy,
    Html,
    Json,
    Luau,
    Make,
    Nim,
    Odin,
    Pascal,
    Racket,
    Scheme,
    Solidity,
    Svelte,
    Sv,
    Toml,
    Verilog,
    Vhdl,
    Yaml,
    Xml,
    Ejs,
    Vb,
    Razor,
    Astro,
    Dm,
    Perl,
    Vue,
    Apex,
    Cobol,
    Liquid,
    Robot,
    Sln,
    Toc,
    Clojure,
    Dfm,
    DmData,
    Mli,
    Dockerfile,
}

impl Lang {
    pub fn from_path(p: &str) -> Option<Lang> {
        let file = p.rsplit('/').next().unwrap_or(p);
        match file {
            "CMakeLists.txt" => return Some(Lang::Cmake),
            "Makefile" | "makefile" | "GNUmakefile" => return Some(Lang::Make),
            _ => {}
        }
        if file == "Dockerfile" || file == "Containerfile" || file.starts_with("Dockerfile.") || file.ends_with(".dockerfile") {
            return Some(Lang::Dockerfile);
        }
        let ext = p.rsplit('.').next()?;
        // Fortran and COBOL sources are often upper case (`.F90`, `.CBL`); `.R` is R already
        let lower = ext.to_ascii_lowercase();
        let ext = if matches!(ext, "R") { ext } else if ext != lower && Lang::from_ext(&lower).is_some() { lower.as_str() } else { ext };
        Lang::from_ext(ext)
    }
    /// A script without an extension: the `#!` line names the language (`#!/bin/sh`, `#!/usr/bin/env python3`)
    pub fn from_shebang(head: &[u8]) -> Option<Lang> {
        let line = head.strip_prefix(b"#!")?.split(|b| *b == b'\n').next()?;
        let line = String::from_utf8_lossy(line);
        let mut words = line.split_whitespace();
        let mut prog = words.next()?.rsplit('/').next()?;
        if prog == "env" {
            prog = words.find(|w| !w.starts_with('-') && !w.contains('='))?;
        }
        let prog = prog.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        Some(match prog {
            "sh" | "bash" | "dash" | "ash" | "zsh" | "ksh" | "mksh" => Lang::Bash,
            "python" => Lang::Python,
            "node" | "nodejs" | "bun" | "deno" => Lang::Js,
            "ruby" => Lang::Ruby,
            "lua" | "luajit" => Lang::Lua,
            "perl" => Lang::Perl,
            _ => return None,
        })
    }
    fn from_ext(ext: &str) -> Option<Lang> {
        Some(match ext {
            "rs" => Lang::Rust,
            "py" => Lang::Python,
            "js" | "mjs" | "cjs" | "jsx" => Lang::Js,
            "ts" | "mts" | "cts" => Lang::Ts,
            "tsx" => Lang::Tsx,
            "go" => Lang::Go,
            "c" | "h" => Lang::C,
            "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => Lang::Cpp,
            "java" => Lang::Java,
            "sh" | "bash" => Lang::Bash,
            "gd" => Lang::Gd,
            "cs" => Lang::Cs,
            "rb" | "rake" | "gemspec" => Lang::Ruby,
            "php" => Lang::Php,
            "kt" | "kts" => Lang::Kotlin,
            "lua" => Lang::Lua,
            "swift" => Lang::Swift,
            "scala" | "sc" => Lang::Scala,
            "zig" => Lang::Zig,
            "ex" | "exs" => Lang::Elixir,
            "dart" => Lang::Dart,
            "hs" => Lang::Haskell,
            "ml" => Lang::Ocaml,
            "jl" => Lang::Julia,
            "r" | "R" => Lang::R,
            "tf" | "hcl" | "tfvars" => Lang::Hcl,
            "nix" => Lang::Nix,
            "erl" | "hrl" => Lang::Erlang,
            "ps1" | "psm1" => Lang::Powershell,
            "m" => Lang::Objc,
            "proto" => Lang::Proto,
            "sql" => Lang::Sql,
            "md" | "markdown" => Lang::Markdown,
            "adb" | "ads" | "ada" => Lang::Ada,
            "cmake" => Lang::Cmake,
            "lisp" | "lsp" | "cl" | "asd" => Lang::Lisp,
            "cr" => Lang::Crystal,
            "css" => Lang::Css,
            "cu" | "cuh" => Lang::Cuda,
            "d" => Lang::D,
            "el" => Lang::Elisp,
            "elm" => Lang::Elm,
            "fish" => Lang::Fish,
            "f90" | "f95" | "f03" | "f08" | "f" | "for" => Lang::Fortran,
            "fs" | "fsx" => Lang::Fsharp,
            "gleam" => Lang::Gleam,
            "glsl" | "vert" | "frag" => Lang::Glsl,
            "graphql" | "gql" => Lang::Graphql,
            "groovy" | "gradle" | "gvy" => Lang::Groovy,
            "html" | "htm" => Lang::Html,
            "vue" => Lang::Vue,
            "pl" | "pm" | "psgi" => Lang::Perl,
            "cls" | "trigger" => Lang::Apex,
            "cbl" | "cob" | "cobol" | "cpy" => Lang::Cobol,
            "liquid" => Lang::Liquid,
            "robot" | "resource" => Lang::Robot,
            "sln" => Lang::Sln,
            "toc" => Lang::Toc,
            "clj" | "cljs" | "cljc" => Lang::Clojure,
            "dfm" | "lfm" => Lang::Dfm,
            "dmf" | "dmi" | "dmm" => Lang::DmData,
            "mli" => Lang::Mli,
            "lpk" => Lang::Xml,
            "dockerfile" => Lang::Dockerfile,
            "json" => Lang::Json,
            "luau" => Lang::Luau,
            "mk" => Lang::Make,
            "nim" | "nims" => Lang::Nim,
            "odin" => Lang::Odin,
            "pas" | "pp" | "dpr" | "dpk" | "lpr" | "inc" => Lang::Pascal,
            "rkt" => Lang::Racket,
            "scm" | "ss" => Lang::Scheme,
            "sol" => Lang::Solidity,
            "svelte" => Lang::Svelte,
            "sv" | "svh" => Lang::Sv,
            "toml" => Lang::Toml,
            "v" | "vh" => Lang::Verilog,
            "vhd" | "vhdl" => Lang::Vhdl,
            "yml" | "yaml" => Lang::Yaml,
            "xml" | "csproj" | "fsproj" | "vbproj" | "xaml" | "axaml" | "slnx" | "props" | "targets" | "xsd" => Lang::Xml,
            "ejs" => Lang::Ejs,
            "vb" => Lang::Vb,
            "razor" | "cshtml" => Lang::Razor,
            "astro" => Lang::Astro,
            "dm" | "dme" => Lang::Dm,
            // Arduino and Metal sketches are C++, Objective-C++ is read as Objective-C, ArkTS as TypeScript
            "ino" | "metal" => Lang::Cpp,
            "mm" => Lang::Objc,
            "ets" => Lang::Ts,
            "escript" => Lang::Erlang,
            "psd1" => Lang::Powershell,
            "mdx" | "qmd" => Lang::Markdown,
            _ => return None,
        })
    }
    /// every language, for turning a name from a rule file back into a `Lang`
    pub const ALL: &'static [Lang] = &[Lang::Rust, Lang::Python, Lang::Js, Lang::Ts, Lang::Tsx, Lang::Go, Lang::C, Lang::Cpp, Lang::Java, Lang::Bash, Lang::Cs, Lang::Ruby, Lang::Php, Lang::Kotlin, Lang::Lua, Lang::Gd, Lang::Swift, Lang::Scala, Lang::Zig, Lang::Elixir, Lang::Dart, Lang::Haskell, Lang::Ocaml, Lang::Julia, Lang::R, Lang::Hcl, Lang::Nix, Lang::Erlang, Lang::Powershell, Lang::Objc, Lang::Proto, Lang::Sql, Lang::Markdown, Lang::Ada, Lang::Cmake, Lang::Lisp, Lang::Crystal, Lang::Css, Lang::Cuda, Lang::D, Lang::Elisp, Lang::Elm, Lang::Fish, Lang::Fortran, Lang::Fsharp, Lang::Gleam, Lang::Glsl, Lang::Graphql, Lang::Groovy, Lang::Html, Lang::Json, Lang::Luau, Lang::Make, Lang::Nim, Lang::Odin, Lang::Pascal, Lang::Racket, Lang::Scheme, Lang::Solidity, Lang::Svelte, Lang::Sv, Lang::Toml, Lang::Verilog, Lang::Vhdl, Lang::Yaml, Lang::Xml, Lang::Ejs, Lang::Vb, Lang::Razor, Lang::Astro, Lang::Dm, Lang::Perl, Lang::Vue, Lang::Apex, Lang::Cobol, Lang::Liquid, Lang::Robot, Lang::Sln, Lang::Toc, Lang::Clojure, Lang::Dfm, Lang::DmData, Lang::Mli, Lang::Dockerfile];
    /// `rust`, `c`, `bash` ... as `name()` writes them, plus the common long forms
    pub fn from_name(n: &str) -> Option<Lang> {
        let n = n.trim().to_ascii_lowercase();
        let n = match n.as_str() {
            "javascript" | "jsx" => "js",
            "typescript" => "ts",
            "sh" | "shell" | "zsh" => "bash",
            "c++" => "cpp",
            "c#" | "cs" => "csharp",
            "golang" => "go",
            "py" => "python",
            "rs" => "rust",
            x => x,
        };
        Lang::ALL.iter().copied().find(|l| l.name() == n)
    }
    pub fn name(self) -> &'static str {
        match self {
            Lang::Rust => "rust",
            Lang::Python => "python",
            Lang::Js => "js",
            Lang::Ts => "ts",
            Lang::Tsx => "tsx",
            Lang::Go => "go",
            Lang::C => "c",
            Lang::Cpp => "cpp",
            Lang::Java => "java",
            Lang::Bash => "bash",
            Lang::Gd => "gdscript",
            Lang::Cs => "csharp",
            Lang::Ruby => "ruby",
            Lang::Php => "php",
            Lang::Kotlin => "kotlin",
            Lang::Lua => "lua",
            Lang::Swift => "swift",
            Lang::Scala => "scala",
            Lang::Zig => "zig",
            Lang::Elixir => "elixir",
            Lang::Dart => "dart",
            Lang::Haskell => "haskell",
            Lang::Ocaml => "ocaml",
            Lang::Julia => "julia",
            Lang::R => "r",
            Lang::Hcl => "hcl",
            Lang::Nix => "nix",
            Lang::Erlang => "erlang",
            Lang::Powershell => "powershell",
            Lang::Objc => "objc",
            Lang::Proto => "proto",
            Lang::Sql => "sql",
            Lang::Markdown => "md",
            Lang::Ada => "ada",
            Lang::Cmake => "cmake",
            Lang::Lisp => "commonlisp",
            Lang::Crystal => "crystal",
            Lang::Css => "css",
            Lang::Cuda => "cuda",
            Lang::D => "d",
            Lang::Elisp => "elisp",
            Lang::Elm => "elm",
            Lang::Fish => "fish",
            Lang::Fortran => "fortran",
            Lang::Fsharp => "fsharp",
            Lang::Gleam => "gleam",
            Lang::Glsl => "glsl",
            Lang::Graphql => "graphql",
            Lang::Groovy => "groovy",
            Lang::Html => "html",
            Lang::Json => "json",
            Lang::Luau => "luau",
            Lang::Make => "make",
            Lang::Nim => "nim",
            Lang::Odin => "odin",
            Lang::Pascal => "pascal",
            Lang::Racket => "racket",
            Lang::Scheme => "scheme",
            Lang::Solidity => "solidity",
            Lang::Svelte => "svelte",
            Lang::Sv => "systemverilog",
            Lang::Toml => "toml",
            Lang::Verilog => "verilog",
            Lang::Vhdl => "vhdl",
            Lang::Yaml => "yaml",
            Lang::Xml => "xml",
            Lang::Ejs => "ejs",
            Lang::Vb => "vb",
            Lang::Razor => "razor",
            Lang::Astro => "astro",
            Lang::Dm => "dm",
            Lang::Perl => "perl",
            Lang::Vue => "vue",
            Lang::Apex => "apex",
            Lang::Cobol => "cobol",
            Lang::Liquid => "liquid",
            Lang::Robot => "robot",
            Lang::Sln => "sln",
            Lang::Toc => "toc",
            Lang::Clojure => "clojure",
            Lang::Dfm => "dfm",
            Lang::DmData => "dm-data",
            Lang::Mli => "ocaml",
            Lang::Dockerfile => "dockerfile",
        }
    }
    pub(crate) fn ts(self) -> Option<tree_sitter::Language> {
        Some(match self {
            Lang::Rust => tree_sitter_rust::LANGUAGE.into(),
            Lang::Python => tree_sitter_python::LANGUAGE.into(),
            Lang::Js => tree_sitter_javascript::LANGUAGE.into(),
            Lang::Ts => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Lang::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Lang::Go => tree_sitter_go::LANGUAGE.into(),
            Lang::C => tree_sitter_c::LANGUAGE.into(),
            Lang::Cpp => tree_sitter_cpp::LANGUAGE.into(),
            Lang::Java => tree_sitter_java::LANGUAGE.into(),
            Lang::Bash => tree_sitter_bash::LANGUAGE.into(),
            Lang::Gd => tree_sitter_gdscript::LANGUAGE.into(),
            Lang::Cs => tree_sitter_c_sharp::LANGUAGE.into(),
            Lang::Ruby => tree_sitter_ruby::LANGUAGE.into(),
            Lang::Php => tree_sitter_php::LANGUAGE_PHP.into(),
            Lang::Kotlin => tree_sitter_kotlin_ng::LANGUAGE.into(),
            Lang::Lua => tree_sitter_lua::LANGUAGE.into(),
            Lang::Swift => tree_sitter_swift::LANGUAGE.into(),
            Lang::Scala => tree_sitter_scala::LANGUAGE.into(),
            Lang::Zig => tree_sitter_zig::LANGUAGE.into(),
            Lang::Elixir => tree_sitter_elixir::LANGUAGE.into(),
            Lang::Dart => tree_sitter_dart::LANGUAGE.into(),
            Lang::Haskell => tree_sitter_haskell::LANGUAGE.into(),
            Lang::Ocaml => tree_sitter_ocaml::LANGUAGE_OCAML.into(),
            Lang::Julia => tree_sitter_julia::LANGUAGE.into(),
            Lang::R => tree_sitter_r::LANGUAGE.into(),
            Lang::Hcl => tree_sitter_hcl::LANGUAGE.into(),
            Lang::Nix => tree_sitter_nix::LANGUAGE.into(),
            Lang::Erlang => tree_sitter_erlang::LANGUAGE.into(),
            Lang::Powershell => tree_sitter_powershell::LANGUAGE.into(),
            Lang::Objc => tree_sitter_objc::LANGUAGE.into(),
            Lang::Proto => tree_sitter_proto::LANGUAGE.into(),
            Lang::Ada => tree_sitter_ada::LANGUAGE.into(),
            Lang::Cmake => tree_sitter_cmake::LANGUAGE.into(),
            Lang::Lisp => tree_sitter_commonlisp::LANGUAGE_COMMONLISP.into(),
            Lang::Crystal => tree_sitter_crystal::LANGUAGE.into(),
            Lang::Css => tree_sitter_css::LANGUAGE.into(),
            Lang::Cuda => tree_sitter_cuda::LANGUAGE.into(),
            Lang::D => tree_sitter_d::LANGUAGE.into(),
            Lang::Elisp => tree_sitter_elisp::LANGUAGE.into(),
            Lang::Elm => tree_sitter_elm::LANGUAGE.into(),
            Lang::Fish => tree_sitter_fish::language().into(),
            Lang::Fortran => tree_sitter_fortran::LANGUAGE.into(),
            Lang::Fsharp => tree_sitter_fsharp::LANGUAGE_FSHARP.into(),
            Lang::Gleam => tree_sitter_gleam::LANGUAGE.into(),
            Lang::Glsl => tree_sitter_glsl::LANGUAGE_GLSL.into(),
            Lang::Graphql => tree_sitter_graphql::LANGUAGE.into(),
            Lang::Groovy => tree_sitter_groovy::LANGUAGE.into(),
            Lang::Html => tree_sitter_html::LANGUAGE.into(),
            Lang::Json => tree_sitter_json::LANGUAGE.into(),
            Lang::Luau => tree_sitter_luau::LANGUAGE.into(),
            Lang::Make => tree_sitter_make::LANGUAGE.into(),
            Lang::Nim => tree_sitter_nim::LANGUAGE.into(),
            Lang::Odin => tree_sitter_odin::LANGUAGE.into(),
            Lang::Pascal => tree_sitter_pascal::LANGUAGE.into(),
            Lang::Racket => tree_sitter_racket::LANGUAGE.into(),
            Lang::Scheme => tree_sitter_scheme::LANGUAGE.into(),
            Lang::Solidity => tree_sitter_solidity::LANGUAGE.into(),
            Lang::Svelte => tree_sitter_svelte_ng::LANGUAGE.into(),
            Lang::Sv => tree_sitter_systemverilog::LANGUAGE.into(),
            Lang::Toml => tree_sitter_toml_ng::LANGUAGE.into(),
            Lang::Verilog => tree_sitter_verilog::LANGUAGE.into(),
            Lang::Vhdl => tree_sitter_vhdl::LANGUAGE.into(),
            Lang::Yaml => tree_sitter_yaml::LANGUAGE.into(),
            Lang::Xml => tree_sitter_xml::LANGUAGE_XML.into(),
            Lang::Ejs => tree_sitter_embedded_template::LANGUAGE.into(),
            Lang::Vb => tree_sitter_vb_dotnet::LANGUAGE.into(),
            Lang::Razor => tree_sitter_razor::LANGUAGE.into(),
            Lang::Astro => tree_sitter_astro_next::LANGUAGE.into(),
            Lang::Dm => tree_sitter_dm::LANGUAGE.into(),
            Lang::Perl => ts_parser_perl::LANGUAGE.into(),
            Lang::Vue => tree_sitter_vue_next::LANGUAGE.into(),
            Lang::Apex => tree_sitter_sfapex::apex::LANGUAGE.into(),
            Lang::Mli => tree_sitter_ocaml::LANGUAGE_OCAML_INTERFACE.into(),
            Lang::Dockerfile => tree_sitter_containerfile::LANGUAGE.into(),
            Lang::Cobol | Lang::Liquid | Lang::Robot | Lang::Sln | Lang::Toc | Lang::Clojure | Lang::Dfm | Lang::DmData => return None,
            Lang::Sql | Lang::Markdown => return None,
        })
    }
}

pub struct Sym {
    pub kind: &'static str,
    pub name: String,
    pub line: u32,
    pub end: u32,
    pub sig: String,
    /// index into `Parsed::syms`; None = top level in the file
    pub parent: Option<usize>,
    /// first line of the comment above (or the docstring inside), empty if none
    pub doc: String,
}

/// A field, enum variant, parameter or return type of a symbol, with its type as written.
pub struct Member {
    pub owner: usize,
    /// field | variant | param | ret
    pub kind: &'static str,
    pub name: String,
    pub ty: String,
    pub line: u32,
}

/// One use of a type in a declaration. Built-in and std types (String, int, Vec ...) are kept here for
/// SQL but never become graph nodes or edges, so they cannot turn into hubs.
pub struct TypeUse {
    pub src: Option<usize>,
    pub name: String,
    /// param | ret | field | type
    pub role: &'static str,
    pub line: u32,
    pub builtin: bool,
}

pub struct Ref {
    /// index into `Parsed::syms`; None = at file level
    pub src: Option<usize>,
    pub name: String,
    /// calls | extends | implements
    pub kind: &'static str,
    pub line: u32,
    /// called as `receiver.name()`: matched by name only, the receiver's type is unknown
    pub method: bool,
}

#[derive(Default)]
pub struct Parsed {
    pub syms: Vec<Sym>,
    pub refs: Vec<Ref>,
    pub imports: Vec<(String, u32)>,
    /// for each entry of `imports`: the finer edge kind it also gets ("" when the plain `imports` edge says it all)
    pub kinds: Vec<&'static str>,
    pub members: Vec<Member>,
    pub types: Vec<TypeUse>,
    pub lines: u32,
}

/// std / primitive / placeholder type names that are not worth a node of their own
fn is_builtin(lang: Lang, n: &str) -> bool {
    if n.len() == 1 && n.as_bytes()[0].is_ascii_uppercase() {
        return true; // T, U: a generic parameter
    }
    let list: &[&str] = match lang {
        Lang::Rust => &["String", "str", "Vec", "VecDeque", "Option", "Result", "Box", "Rc", "Arc", "Weak", "Cell", "RefCell", "Mutex", "RwLock", "HashMap", "HashSet", "BTreeMap", "BTreeSet", "BinaryHeap", "Path", "PathBuf", "OsString", "OsStr", "CString", "Cow", "Self", "Duration", "Instant", "SystemTime", "Ordering", "PhantomData", "Pin", "Error", "Formatter", "Atomic", "AtomicBool", "AtomicU64", "AtomicUsize", "AtomicI64", "AtomicU32", "Infallible"],
        Lang::Python => &["int", "str", "float", "bool", "bytes", "bytearray", "complex", "list", "dict", "set", "frozenset", "tuple", "object", "type", "None", "Any", "Optional", "Union", "List", "Dict", "Set", "FrozenSet", "Tuple", "Callable", "Iterable", "Iterator", "Sequence", "Mapping", "Type", "Self", "Path", "Literal", "ClassVar", "Final", "Awaitable", "Generator", "Coroutine"],
        Lang::Js | Lang::Ts | Lang::Tsx => &["Array", "Promise", "Record", "Partial", "Required", "Readonly", "ReadonlyArray", "Pick", "Omit", "Map", "Set", "WeakMap", "Date", "Error", "RegExp", "Function", "Object", "String", "Number", "Boolean", "Symbol", "BigInt", "Uint8Array", "ArrayBuffer"],
        Lang::Go => &["string", "int", "int8", "int16", "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "float32", "float64", "complex64", "complex128", "bool", "byte", "rune", "error", "any", "comparable"],
        Lang::C => &["size_t", "ssize_t", "ptrdiff_t", "intptr_t", "uintptr_t", "int8_t", "int16_t", "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "bool", "FILE", "off_t", "time_t", "pid_t", "wchar_t", "va_list"],
        Lang::Cpp => &["size_t", "string", "vector", "map", "set", "unique_ptr", "shared_ptr", "optional", "bool", "int8_t", "int16_t", "int32_t", "int64_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "ptrdiff_t"],
        Lang::Java => &["String", "Object", "Integer", "Long", "Double", "Float", "Boolean", "Character", "Byte", "Short", "List", "Map", "Set", "ArrayList", "HashMap", "HashSet", "Optional", "Exception", "Class", "Void", "Iterable", "Collection"],
        Lang::Gd => &["int", "float", "bool", "String", "StringName", "Array", "Dictionary", "Vector2", "Vector3", "Vector2i", "Vector3i", "Color", "Transform2D", "Transform3D", "NodePath", "Callable", "Signal", "Variant", "Object", "RefCounted", "Resource", "Node", "Node2D", "Node3D", "PackedScene", "Rect2", "Basis", "Quaternion", "AABB", "PackedStringArray", "PackedVector3Array", "PackedVector2Array", "PackedByteArray", "PackedInt32Array", "PackedFloat32Array", "RID"],
        Lang::Cs => &["string", "int", "long", "short", "byte", "bool", "double", "float", "decimal", "char", "object", "void", "String", "Object", "List", "Dictionary", "IEnumerable", "IList", "ICollection", "HashSet", "Task", "Action", "Func", "Exception", "DateTime", "Guid", "TimeSpan", "Nullable", "Array", "Tuple"],
        Lang::Ruby => &["String", "Integer", "Float", "Array", "Hash", "Symbol", "Object", "NilClass", "TrueClass", "FalseClass", "Proc", "Range", "Regexp", "Time", "Comparable", "Enumerable", "Kernel", "StandardError"],
        Lang::Php => &["string", "int", "float", "bool", "array", "object", "mixed", "void", "null", "callable", "iterable", "self", "static", "never", "false", "true", "Closure", "Exception", "Throwable", "DateTime", "DateTimeInterface", "ArrayAccess", "Countable", "Iterator", "Traversable", "Stringable", "JsonSerializable"],
        Lang::Kotlin => &["String", "Int", "Long", "Short", "Byte", "Double", "Float", "Boolean", "Char", "Any", "Unit", "Nothing", "List", "MutableList", "Map", "MutableMap", "Set", "MutableSet", "Array", "Pair", "Triple", "Sequence", "Collection", "Iterable", "Throwable", "Exception", "Result", "Comparable", "Function"],
        Lang::Bash | Lang::Lua | Lang::Sql | Lang::Markdown => &[],
        Lang::Swift => &["String", "Int", "Double", "Float", "Bool", "Character", "Array", "Dictionary", "Set", "Optional", "Any", "AnyObject", "Void", "Data", "Date", "URL", "Error", "UInt8", "Int64", "UInt", "Self"],
        Lang::Scala => &["String", "Int", "Long", "Double", "Float", "Boolean", "Char", "Byte", "Short", "Unit", "Any", "AnyRef", "Nothing", "Option", "Some", "None", "List", "Seq", "Map", "Set", "Vector", "Array", "Either", "Try", "Future", "Throwable", "Exception"],
        Lang::Dart => &["String", "int", "double", "num", "bool", "dynamic", "void", "Object", "List", "Map", "Set", "Iterable", "Future", "Stream", "Function", "Null", "Never", "Type", "DateTime", "Duration", "Exception", "Error"],
        Lang::Objc => &["NSString", "NSArray", "NSDictionary", "NSNumber", "NSObject", "NSInteger", "NSUInteger", "CGFloat", "BOOL", "SEL", "Class", "id", "NSError", "NSData", "NSDate", "NSURL", "NSMutableArray", "NSMutableDictionary", "size_t", "uint8_t", "uint32_t", "int32_t", "int64_t", "uint64_t"],
        Lang::Fsharp => &["string", "int", "int64", "uint", "uint64", "float", "float32", "double", "bool", "byte", "char", "decimal", "unit", "obj", "list", "option", "seq", "array", "exn", "bigint", "voption", "Task", "Async", "Result", "Map", "Set", "String", "Object", "IDisposable"],
        Lang::Elm => &["String", "Int", "Float", "Bool", "Char", "List", "Maybe", "Result", "Cmd", "Sub", "Html", "Attribute", "Array", "Dict", "Set", "Never", "Order", "Msg", "Model"],
        Lang::Graphql => &["ID", "String", "Int", "Float", "Boolean"],
        Lang::Pascal => &["Integer", "String", "Boolean", "Char", "Byte", "Word", "Cardinal", "Int64", "UInt64", "Double", "Single", "Real", "Extended", "Currency", "Pointer", "Variant", "AnsiString", "WideString", "UnicodeString", "ShortInt", "SmallInt", "LongInt", "LongWord", "TObject", "TClass", "Exception", "TStrings", "TStringList", "TComponent", "IInterface", "IUnknown"],
        Lang::Proto => &["double", "float", "int32", "int64", "uint32", "uint64", "sint32", "sint64", "fixed32", "fixed64", "sfixed32", "sfixed64", "bool", "string", "bytes", "Timestamp", "Duration", "Any", "Empty", "Struct", "Value"],
        _ => &[],
    };
    list.contains(&n)
}

/// What a language without hand-written rules needs: which node kinds define symbols (and of what kind), which are
/// calls, which are imports. Names come from the `name` field or the first identifier child; the callee of a call
/// from `function` / `callee` / `name` / its first child. Add a language here before writing code for it.
struct Spec {
    defs: &'static [(&'static str, &'static str)],
    calls: &'static [&'static str],
    imports: &'static [&'static str],
    /// (node kind, ref kind): the type names under it are what the enclosing symbol extends or implements
    bases: &'static [(&'static str, &'static str)],
    /// node kinds that name a type being used
    types: &'static [&'static str],
}

fn spec(l: Lang) -> Option<&'static Spec> {
    macro_rules! s {
        ($d:expr, $c:expr, $i:expr, $b:expr, $t:expr) => {{
            static S: Spec = Spec { defs: $d, calls: $c, imports: $i, bases: $b, types: $t };
            &S
        }};
    }
    Some(match l {
        Lang::Swift => s!(&[("protocol_declaration", "trait"), ("class_declaration", "class"), ("function_declaration", "fn"), ("protocol_function_declaration", "fn")], &["call_expression"], &["import_declaration"], &[("inheritance_specifier", "extends")], &["user_type"]),
        Lang::Scala => s!(&[("trait_definition", "trait"), ("class_definition", "class"), ("object_definition", "class"), ("enum_definition", "enum"), ("function_definition", "fn"), ("function_declaration", "fn")], &["call_expression"], &["import_declaration"], &[("extends_clause", "extends")], &[]),
        Lang::Zig => s!(&[("function_declaration", "fn"), ("test_declaration", "fn")], &["call_expression"], &[], &[], &[]),
        Lang::Elixir => s!(&[], &[], &[], &[], &[]),
        Lang::Dart => s!(&[("class_declaration", "class"), ("mixin_declaration", "trait"), ("enum_declaration", "enum"), ("function_declaration", "fn"), ("method_declaration", "fn")], &["call_expression"], &["import_specification"], &[("superclass", "extends"), ("interfaces", "implements"), ("mixins", "implements")], &["type_identifier"]),
        Lang::Haskell => s!(&[("function", "fn"), ("data_type", "struct"), ("newtype", "struct"), ("class", "trait"), ("instance", "impl"), ("type_synonym", "type")], &["apply"], &["import"], &[], &[]),
        Lang::Ocaml | Lang::Mli => s!(&[("module_binding", "mod"), ("type_binding", "type"), ("let_binding", "fn"), ("value_specification", "fn"), ("external", "fn"), ("module_type_definition", "interface")], &["application_expression"], &["open_module"], &[], &[]),
        Lang::Perl => s!(&[("package_statement", "class"), ("subroutine_declaration_statement", "fn")], &["function_call_expression", "method_call_expression"], &[], &[], &[]),
        Lang::Julia => s!(&[("module_definition", "mod"), ("struct_definition", "struct"), ("abstract_definition", "type"), ("primitive_definition", "type"), ("function_definition", "fn"), ("macro_definition", "macro")], &["call_expression"], &["using_statement", "import_statement"], &[], &[]),
        Lang::R => s!(&[], &["call"], &[], &[], &[]),
        Lang::Hcl => s!(&[], &[], &[], &[], &[]),
        Lang::Nix => s!(&[], &[], &[], &[], &[]),
        Lang::Erlang => s!(&[("module_attribute", "mod"), ("fun_decl", "fn"), ("record_decl", "struct")], &["call"], &["pp_include", "pp_include_lib", "import_attribute"], &[], &[]),
        Lang::Powershell => s!(&[("function_statement", "fn"), ("class_statement", "class"), ("class_method_definition", "fn"), ("enum_statement", "enum")], &["command"], &[], &[], &[]),
        Lang::Objc => s!(&[("class_interface", "class"), ("class_implementation", "impl"), ("protocol_declaration", "trait"), ("method_definition", "fn"), ("function_definition", "fn")], &["call_expression", "message_expression"], &["preproc_include"], &[], &["type_identifier"]),
        Lang::Ada => s!(&[("package_body", "mod"), ("package_declaration", "mod"), ("function_specification", "fn"), ("procedure_specification", "fn")], &["procedure_call_statement"], &["with_clause"], &[], &[]),
        Lang::Cmake => s!(&[("function_command", "fn"), ("macro_command", "macro")], &["normal_command"], &[], &[], &[]),
        Lang::Lisp => s!(&[("defun", "fn")], &[], &[], &[], &[]),
        // Crystal and Nim have grammars that parse little more than calls: `outline()` reads their declarations
        Lang::Crystal => s!(&[], &[], &[], &[], &[]),
        Lang::Css => s!(&[("rule_set", "rule")], &[], &["import_statement"], &[], &[]),
        Lang::Cuda => s!(&[("function_definition", "fn"), ("struct_specifier", "struct"), ("class_specifier", "class")], &["call_expression"], &["preproc_include"], &[], &["type_identifier"]),
        Lang::D => s!(&[("class_declaration", "class"), ("struct_declaration", "struct"), ("interface_declaration", "interface"), ("enum_declaration", "enum"), ("function_declaration", "fn")], &["call_expression"], &["import_declaration"], &[("base_class", "extends")], &[]),
        Lang::Elisp => s!(&[("function_definition", "fn"), ("macro_definition", "macro"), ("special_form", "const")], &[], &[], &[], &[]),
        Lang::Elm => s!(&[("module_declaration", "mod"), ("type_declaration", "enum"), ("type_alias_declaration", "type"), ("port_annotation", "fn"), ("value_declaration", "fn")], &["function_call_expr"], &["import_clause"], &[], &["type_ref"]),
        Lang::Fish => s!(&[("function_definition", "fn")], &["command"], &[], &[], &[]),
        Lang::Fortran => s!(&[("module", "mod"), ("submodule", "mod"), ("program", "fn"), ("function", "fn"), ("subroutine", "fn"), ("derived_type_definition", "struct")], &["subroutine_call", "call_expression"], &["use_statement", "include_statement"], &[("base_type_specifier", "extends")], &["derived_type"]),
        Lang::Fsharp => s!(&[("named_module", "mod"), ("module_defn", "mod"), ("record_type_defn", "struct"), ("union_type_defn", "enum"), ("enum_type_defn", "enum"), ("anon_type_defn", "class"), ("type_abbrev_defn", "type"), ("delegate_type_defn", "type"), ("member_defn", "fn"), ("function_or_value_defn", "fn")], &["application_expression"], &["import_decl"], &[("class_inherits_decl", "extends"), ("interface_implementation", "implements")], &["simple_type"]),
        Lang::Gleam => s!(&[("function", "fn"), ("type_name", "type")], &["function_call"], &["import"], &[], &[]),
        Lang::Glsl => s!(&[("function_definition", "fn"), ("struct_specifier", "struct")], &["call_expression"], &["preproc_include"], &[], &["type_identifier"]),
        Lang::Graphql => s!(&[("object_type_definition", "struct"), ("interface_type_definition", "trait"), ("enum_type_definition", "enum"), ("input_object_type_definition", "struct"), ("union_type_definition", "type"), ("scalar_type_definition", "type"), ("object_type_extension", "impl"), ("interface_type_extension", "impl"), ("directive_definition", "macro"), ("operation_definition", "fn"), ("fragment_definition", "fn")], &["fragment_spread"], &[], &[("implements_interfaces", "implements")], &["named_type"]),
        Lang::Groovy => s!(&[("class_declaration", "class"), ("interface_declaration", "interface"), ("enum_declaration", "enum"), ("method_declaration", "fn"), ("function_definition", "fn")], &["method_invocation"], &["import_declaration"], &[("superclass", "extends"), ("super_interfaces", "implements"), ("extends_interfaces", "extends")], &["type_identifier"]),
        // `html_pass()` reads tags and attributes; `<script>` and `<style>` bodies are parsed again as JS and CSS
        Lang::Html => s!(&[], &[], &[], &[], &[]),
        Lang::Json => s!(&[], &[], &[], &[], &[]),
        Lang::Luau => s!(&[("function_declaration", "fn"), ("type_definition", "type")], &["function_call"], &[], &[], &[]),
        Lang::Make => s!(&[("rule", "fn"), ("variable_assignment", "const"), ("define_directive", "macro")], &[], &["include_directive"], &[], &[]),
        Lang::Nim => s!(&[], &[], &[], &[], &[]),
        Lang::Odin => s!(&[("procedure_declaration", "fn"), ("struct_declaration", "struct"), ("enum_declaration", "enum"), ("union_declaration", "struct")], &["call_expression"], &["import_declaration"], &[], &[]),
        Lang::Pascal => s!(&[("declType", "type"), ("defProc", "fn")], &["exprCall"], &[], &[("declClass", "extends"), ("declIntf", "extends")], &["typeref"]),
        Lang::Racket => s!(&[], &[], &[], &[], &[]),
        Lang::Scheme => s!(&[], &[], &[], &[], &[]),
        Lang::Solidity => s!(&[("contract_declaration", "class"), ("library_declaration", "class"), ("interface_declaration", "interface"), ("function_definition", "fn"), ("modifier_definition", "fn"), ("event_definition", "fn"), ("struct_declaration", "struct"), ("enum_declaration", "enum")], &["call_expression"], &["import_directive"], &[("inheritance_specifier", "extends")], &[]),
        Lang::Svelte => s!(&[], &[], &[], &[], &[]),
        // a module is a "struct" so that instantiating it is a call the graph resolves, like a constructor
        Lang::Sv => s!(&[("module_declaration", "struct"), ("package_declaration", "mod"), ("program_declaration", "mod"), ("function_body_declaration", "fn"), ("task_body_declaration", "fn"), ("class_declaration", "class"), ("interface_declaration", "interface")], &["tf_call", "module_instantiation", "interface_instantiation", "program_instantiation"], &["include_compiler_directive"], &[("class_type", "extends")], &[]),
        Lang::Toml => s!(&[("table", "section"), ("table_array_element", "section")], &[], &[], &[], &[]),
        Lang::Verilog => s!(&[("module_declaration", "struct"), ("function_body_declaration", "fn"), ("task_body_declaration", "fn")], &["tf_call", "module_instantiation", "checker_instantiation"], &["include_compiler_directive"], &[], &[]),
        Lang::Vhdl => s!(&[("entity_declaration", "struct"), ("architecture_definition", "impl"), ("package_declaration", "mod"), ("function_specification", "fn"), ("procedure_specification", "fn")], &["procedure_call_statement", "component_instantiation_statement"], &["use_clause", "library_clause"], &[], &[]),
        Lang::Yaml => s!(&[], &[], &[], &[], &[]),
        // `xml_pass()` reads elements and attributes; `ejs_pass()` parses the code between the tags as JS
        Lang::Xml | Lang::Ejs => s!(&[], &[], &[], &[], &[]),
        // `Inherits` / `Implements` parse as fields in this grammar, they are read from the source lines in `parse`
        Lang::Vb => s!(&[("class_block", "class"), ("module_block", "mod"), ("structure_block", "struct"), ("interface_block", "interface"), ("enum_block", "enum"), ("namespace_block", "mod"), ("method_declaration", "fn"), ("constructor_declaration", "fn"), ("delegate_declaration", "type")], &["invocation"], &["imports_statement"], &[], &[]),
        Lang::Razor => s!(&[("class_declaration", "class"), ("interface_declaration", "interface"), ("struct_declaration", "struct"), ("enum_declaration", "enum"), ("method_declaration", "fn"), ("local_function_statement", "fn")], &["invocation_expression"], &["razor_using_directive", "using_directive"], &[("base_list", "extends")], &["identifier_type"]),
        Lang::Astro => s!(&[], &[], &[], &[], &[]),
        // `/mob/player` is a subtype of `/mob`; the nesting of the path is the inheritance
        Lang::Dm => s!(&[("type_definition", "class"), ("subtype_definition", "class"), ("proc_definition", "fn"), ("proc_override", "fn"), ("verb_definition", "fn")], &["call_expression"], &["preproc_include"], &[], &[]),
        Lang::Proto => s!(&[("message", "struct"), ("enum", "enum"), ("service", "trait"), ("rpc", "fn")], &[], &["import"], &[], &["message_or_enum_type"]),
        _ => return None,
    })
}

const MAX_DEPTH: usize = 160;

/// heads of Lisp forms that are syntax or control flow, not calls of a user function
const LISP_FORMS: &[&str] = &[
    "if", "cond", "case", "when", "unless", "begin", "begin0", "progn", "prog1", "prog2", "let", "let*", "letrec", "letrec*", "let-values", "let*-values", "named-let", "lambda", "λ", "quote", "quasiquote", "unquote", "unquote-splicing", "set!", "setq", "setf", "setq-local", "and", "or", "not", "do", "else", "provide", "export", "declare", "interactive", "in-package", "defpackage", "case-lambda", "condition-case", "unwind-protect", "save-excursion", "save-restriction", "with-current-buffer", "ignore-errors", "while", "dolist", "dotimes", "loop", "assert", "define-library", "module", "module*", "module+", "begin-for-syntax", "require", "for", "for/list", "for/fold", "for/and", "for/or", "for/sum", "for/vector", "for*", "match", "match-define", "match-let", "with-handlers", "parameterize", "syntax-rules", "syntax-case", "syntax", "pcase", "cl-loop", "cl-flet", "cl-labels", "flet", "labels", "handler-case", "multiple-value-bind", "destructuring-bind", "the", "function", "eval-when", "eval-when-compile", "eval-and-compile", "all-defined-out", "only-in", "prefix-in", "except-in", "rename-in", "for-syntax", "lib", "file",
];

/// `graphify tree FILE`: the syntax tree with field names, to write or check a language table
pub fn dump(lang: Lang, src: &[u8], max_depth: usize) -> String {
    let Some(l) = lang.ts() else { return "no grammar (markdown and sql are parsed by hand)".into() };
    let mut p = Parser::new();
    if p.set_language(&l).is_err() {
        return "grammar mismatch".into();
    }
    let Some(tree) = p.parse(src, None) else { return "parse failed".into() };
    let mut s = String::new();
    let mut cur = tree.walk();
    let mut depth = 0usize;
    loop {
        let n = cur.node();
        if n.is_named() && depth <= max_depth {
            let t = std::str::from_utf8(&src[n.start_byte()..n.end_byte()]).unwrap_or("");
            let leaf = if n.named_child_count() == 0 { format!("  {:?}", t.chars().take(40).collect::<String>()) } else { String::new() };
            s += &format!("{}{}{}{}\n", "  ".repeat(depth), cur.field_name().map(|f| format!("{f}: ")).unwrap_or_default(), n.kind(), leaf);
        }
        if depth < max_depth && cur.goto_first_child() {
            depth += 1;
        } else {
            while !cur.goto_next_sibling() {
                if !cur.goto_parent() {
                    return s;
                }
                depth -= 1;
            }
        }
    }
}

/// 1-based line of a byte offset
fn tag_line(src: &[u8], at: usize) -> u32 {
    src[..at.min(src.len())].iter().filter(|&&b| b == b'\n').count() as u32 + 1
}

/// Parse one file, then name the finer kind of every import: `from x import y` is `imports_from`, `export * from`
/// and `pub use` are `re_exports`, `import()` is `dynamic_import`, `#include` is `includes`. The plain `imports`
/// edge is kept next to it, so older queries keep their rows.
pub fn parse(lang: Lang, src: &[u8], path: &str) -> Parsed {
    let mut out = parse_inner(lang, src, path);
    let text = String::from_utf8_lossy(src);
    crate::rules::apply(lang, &text, path, &mut out);
    if !out.imports.is_empty() {
        let lines: Vec<&str> = text.lines().collect();
        out.kinds = out.imports.iter().map(|(_, l)| import_kind(lang, lines.get((*l as usize).saturating_sub(1)).copied().unwrap_or(""))).collect();
    }
    out
}

fn import_kind(lang: Lang, line: &str) -> &'static str {
    let t = line.trim_start();
    let has = |p: &str| t.contains(p);
    match lang {
        Lang::Python => {
            if has("import_module(") || has("__import__(") {
                "dynamic_import"
            } else if t.starts_with("from ") {
                "imports_from"
            } else {
                ""
            }
        }
        Lang::Js | Lang::Ts | Lang::Tsx | Lang::Svelte | Lang::Vue | Lang::Astro => {
            if t.starts_with("export") && has(" from ") {
                "re_exports"
            } else if has("import(") || has("require(") {
                "dynamic_import"
            } else {
                ""
            }
        }
        Lang::Rust => {
            if t.starts_with("pub use ") || (t.starts_with("pub(") && has(") use ")) {
                "re_exports"
            } else {
                ""
            }
        }
        Lang::C | Lang::Cpp | Lang::Objc | Lang::Cuda | Lang::Glsl => {
            if t.starts_with('#') && (has("include") || has("import")) { "includes" } else { "" }
        }
        Lang::Php => {
            let l = t.to_ascii_lowercase();
            if l.starts_with("include") || l.starts_with("require") { "includes" } else { "" }
        }
        Lang::Dart => {
            if t.starts_with("part ") { "includes" } else { "" }
        }
        Lang::Bash | Lang::Fish => {
            if t.starts_with("source ") || t.starts_with(". ") { "includes" } else { "" }
        }
        Lang::Make => {
            if t.starts_with("include ") || t.starts_with("-include ") || t.starts_with("sinclude ") { "includes" } else { "" }
        }
        Lang::Ejs | Lang::Razor | Lang::Liquid | Lang::Html => {
            if has("include") || has("render") || has("partial") { "includes" } else { "" }
        }
        Lang::Cobol | Lang::Sv | Lang::Verilog | Lang::Vhdl => {
            if t.to_ascii_uppercase().starts_with("COPY ") || has("`include") { "includes" } else { "" }
        }
        _ => "",
    }
}

fn parse_inner(lang: Lang, src: &[u8], path: &str) -> Parsed {
    let mut out = Parsed { lines: src.iter().filter(|&&b| b == b'\n').count() as u32 + 1, ..Default::default() };
    if lang == Lang::Markdown {
        markdown(src, &mut out);
        return out;
    }
    if lang == Lang::Sql {
        sql(src, &mut out);
        return out;
    }
    if matches!(lang, Lang::Cobol | Lang::Liquid | Lang::Robot | Lang::Sln | Lang::Toc | Lang::Clojure | Lang::Dfm | Lang::DmData) {
        crate::extra::scan(lang, src, &mut out);
        return out;
    }
    if matches!(lang, Lang::Crystal | Lang::Nim) {
        outline(lang, src, &mut out);
    }
    let Some(l) = lang.ts() else { return out };
    let mut p = Parser::new();
    if p.set_language(&l).is_err() {
        return out;
    }
    let Some(tree) = p.parse(src, None) else { return out };
    let root = tree.root_node();
    let lines = out.lines;
    if lang == Lang::Dockerfile {
        crate::extra::dockerfile(root, src, &mut out);
        return out;
    }
    // Apex is Java with SOQL, DML and triggers: the same node kinds, so the Java rules read it
    let mut w = Walk { lang: if lang == Lang::Apex { Lang::Java } else { lang }, src, out: &mut out, cand: Vec::new() };
    if lang == Lang::Gd {
        // a GDScript file is a class: class_name (or the file name) owns the members and functions below it
        let mut name = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".gd").to_string();
        let mut base = None;
        let mut c = root.walk();
        for ch in root.children(&mut c) {
            match ch.kind() {
                "class_name_statement" => {
                    if let Some(n) = ch.child_by_field_name("name") {
                        name = w.text(n).to_string();
                    }
                }
                "extends_statement" => base = ch.named_child(0).filter(|t| t.kind() == "type").and_then(|t| t.named_child(0)).map(|t| w.text(t).to_string()),
                _ => {}
            }
        }
        let sig = format!("script {name}{}", base.as_ref().map(|b| format!(" extends {b}")).unwrap_or_default());
        w.out.syms.push(Sym { kind: "class", name, line: 1, end: lines, sig, parent: None, doc: String::new() });
        if let Some(b) = base {
            w.out.refs.push(Ref { src: Some(0), name: b, kind: "extends", line: 1, method: false });
        }
        w.visit(root, Some(0), Some(0), 0);
        return out;
    }
    if matches!(lang, Lang::Html | Lang::Svelte | Lang::Astro | Lang::Vue) {
        w.markup(root, 0);
    } else if lang == Lang::Xml {
        w.xml(root, None, 0);
    } else if lang == Lang::Ejs {
        w.ejs(root);
    } else {
        w.visit(root, None, None, 0);
    }
    // `map(helper)`, `{"go": helper}`: a function used as a value is called through that name
    for (src, name, line) in std::mem::take(&mut w.cand) {
        if out.syms.iter().any(|s| s.name == name && matches!(s.kind, "fn" | "method")) && !out.refs.iter().any(|r| r.src == src && r.name == name && r.kind == "calls") {
            out.refs.push(Ref { src, name: name.clone(), kind: "calls", line, method: false });
            out.refs.push(Ref { src, name, kind: "indirect_call", line, method: false });
        }
    }
    // the original graphify names these as their own relations; the plain kinds stay so older queries still match
    let extra: Vec<Ref> = out
        .refs
        .iter()
        .filter_map(|r| {
            let k = match (lang, r.kind) {
                (Lang::Go, "extends") => "embeds",
                (Lang::Ruby | Lang::Crystal, "implements") => "mixes_in",
                _ => return None,
            };
            Some(Ref { src: r.src, name: r.name.clone(), kind: k, line: r.line, method: r.method })
        })
        .collect();
    out.refs.extend(extra);
    match lang {
        // the grammars see calls only; the declarations came from `outline`, so a call belongs to the routine around it
        Lang::Crystal | Lang::Nim => {
            let owners: Vec<(usize, u32, u32)> = out.syms.iter().enumerate().filter(|(_, s)| matches!(s.kind, "fn" | "method" | "macro")).map(|(i, s)| (i, s.line, s.end)).collect();
            for r in out.refs.iter_mut().filter(|r| r.src.is_none()) {
                r.src = owners.iter().filter(|o| o.1 <= r.line && r.line <= o.2).max_by_key(|o| o.1).map(|o| o.0);
            }
            // the head of a declaration parses as a call too: `def f(x)`, `include Mod(T)`, `template t(x) = x`
            let decl: Vec<(String, u32)> = out.syms.iter().map(|s| (s.name.clone(), s.line)).chain(out.refs.iter().filter(|r| r.kind != "calls").map(|r| (r.name.clone(), r.line))).collect();
            out.refs.retain(|r| r.kind != "calls" || !decl.iter().any(|d| d.0 == r.name && d.1 == r.line));
        }
        Lang::Vb => {
            let text = String::from_utf8_lossy(src);
            let lines: Vec<&str> = text.lines().collect();
            let heads: Vec<(usize, u32, &'static str)> = out.syms.iter().enumerate().filter(|(_, s)| matches!(s.kind, "class" | "struct" | "interface")).map(|(i, s)| (i, s.line, s.kind)).collect();
            for (me, line, _) in heads {
                // the lines right after the header, before the first member
                for (j, raw) in lines.iter().enumerate().skip(line as usize) {
                    let t = raw.trim();
                    if t.is_empty() || t.starts_with('\'') {
                        continue;
                    }
                    let low = t.to_lowercase();
                    let (kind, rest) = if low.starts_with("inherits ") { ("extends", &t[9..]) } else if low.starts_with("implements ") { ("implements", &t[11..]) } else { break };
                    for b in rest.split(',') {
                        let b = b.trim().split('(').next().unwrap_or("").trim();
                        let b = b.rsplit('.').next().unwrap_or("");
                        if !b.is_empty() {
                            out.refs.push(Ref { src: Some(me), name: b.to_string(), kind, line: j as u32 + 1, method: false });
                        }
                    }
                }
            }
        }
        // a Perl `package Foo;` owns the subs written after it, up to the next `package`
        Lang::Perl => {
            let pk: Vec<(usize, u32)> = out.syms.iter().enumerate().filter(|(_, s)| s.kind == "class").map(|(i, s)| (i, s.line)).collect();
            let owner = |line: u32| pk.iter().filter(|p| p.1 <= line).max_by_key(|p| p.1).map(|p| p.0);
            for i in 0..out.syms.len() {
                if out.syms[i].parent.is_none() && matches!(out.syms[i].kind, "fn" | "const" | "note" | "cite") && let Some(o) = owner(out.syms[i].line) {
                    out.syms[i].parent = Some(o);
                    if out.syms[i].kind == "fn" {
                        out.syms[i].kind = "method";
                    }
                }
            }
            for r in out.refs.iter_mut().filter(|r| r.src.is_none() && matches!(r.kind, "extends" | "implements")) {
                r.src = owner(r.line);
            }
        }
        // Fortran ignores case: `CALL Greet` must find `subroutine greet`
        Lang::Fortran => {
            for s in out.syms.iter_mut().filter(|s| s.kind != "note" && s.kind != "cite") {
                s.name = s.name.to_lowercase();
            }
            for r in out.refs.iter_mut() {
                r.name = r.name.to_lowercase();
            }
            for i in out.imports.iter_mut() {
                i.0 = i.0.to_lowercase();
            }
            for t in out.types.iter_mut() {
                t.name = t.name.to_lowercase();
            }
        }
        _ => {}
    }
    out
}

/// Crystal and Nim: their grammars parse little beyond calls (keywords come out as identifiers), so declarations,
/// bases and imports are read line by line. Crystal blocks close with `end`, Nim blocks by indentation.
fn outline(lang: Lang, src: &[u8], out: &mut Parsed) {
    let text = String::from_utf8_lossy(src);
    let lines: Vec<&str> = text.lines().collect();
    let name_of = |s: &str| -> String {
        let s = s.trim_start_matches("self.").trim_start_matches('`');
        s.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '=' | '?' | '!' | '+' | '-' | '*' | '/' | '<' | '>' | '[' | ']') && *c != '*' || *c == '`').collect::<String>().trim_matches('`').trim_end_matches(['*', ':']).to_string()
    };
    let ident = |s: &str| -> String { s.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | ':')).collect::<String>() };
    let doc_of = |i: usize| -> String {
        let mut j = i;
        let mut first = String::new();
        while j > 0 && lines[j - 1].trim_start().starts_with('#') {
            j -= 1;
            first = lines[j].trim_start().trim_start_matches('#').trim().to_string();
        }
        clip(&first, 160)
    };
    let sym = |out: &mut Parsed, kind: &'static str, name: String, i: usize, parent: Option<usize>| -> usize {
        let ln = i as u32 + 1;
        out.syms.push(Sym { kind, name, line: ln, end: ln, sig: clip(lines[i], 200), parent, doc: doc_of(i) });
        out.syms.len() - 1
    };
    if lang == Lang::Crystal {
        let mut stack: Vec<Option<usize>> = Vec::new();
        for (i, raw) in lines.iter().enumerate() {
            let ln = i as u32 + 1;
            let mut t = raw.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if let Some(p) = t.find(" #") && !t[..p].contains(['"', '\'']) {
                t = t[..p].trim_end();
            }
            let mut words = t.split_whitespace().peekable();
            let mut is_abstract = false;
            while let Some(&w) = words.peek() {
                if matches!(w, "abstract" | "private" | "protected" | "public" | "final") {
                    is_abstract |= w == "abstract";
                    words.next();
                } else {
                    break;
                }
            }
            let head = words.next().unwrap_or("");
            let rest: String = words.collect::<Vec<_>>().join(" ");
            let closes = t.ends_with(" end") || t.ends_with(";end");
            let owner = stack.iter().rev().find_map(|x| *x);
            let owner_kind = owner.map(|o| out.syms[o].kind);
            match head {
                "require" => {
                    let w = rest.trim().trim_matches('"');
                    if !w.is_empty() {
                        out.imports.push((w.to_string(), ln));
                    }
                }
                "module" | "class" | "struct" | "enum" | "lib" | "union" | "annotation" => {
                    let kind = match head {
                        "module" | "lib" => "mod",
                        "class" => "class",
                        "enum" => "enum",
                        "annotation" => "type",
                        _ => "struct",
                    };
                    let name = ident(&rest);
                    if name.is_empty() {
                        continue;
                    }
                    let i0 = sym(out, kind, name, i, owner);
                    if let Some((_, base)) = rest.split_once('<') {
                        let b = ident(base.trim());
                        if !b.is_empty() {
                            out.refs.push(Ref { src: Some(i0), name: b, kind: "extends", line: ln, method: false });
                        }
                    }
                    if closes { out.syms[i0].end = ln } else { stack.push(Some(i0)) }
                }
                "def" | "macro" => {
                    let name = name_of(&rest);
                    if name.is_empty() {
                        continue;
                    }
                    let kind = if head == "macro" { "macro" } else if matches!(owner_kind, Some("class" | "struct" | "enum")) { "method" } else { "fn" };
                    let i0 = sym(out, kind, name, i, owner);
                    if is_abstract || closes || owner_kind == Some("mod") && out.syms[i0].sig.contains("lib ") {
                        out.syms[i0].end = ln;
                    } else {
                        stack.push(Some(i0));
                    }
                }
                "fun" if owner_kind == Some("mod") => {
                    let name = name_of(&rest);
                    if !name.is_empty() {
                        sym(out, "fn", name, i, owner);
                    }
                }
                "alias" => {
                    let name = ident(&rest);
                    if !name.is_empty() {
                        sym(out, "type", name, i, owner);
                    }
                }
                "include" | "extend" => {
                    if let Some(o) = owner {
                        let b = ident(rest.trim());
                        if !b.is_empty() {
                            out.refs.push(Ref { src: Some(o), name: b, kind: "implements", line: ln, method: false });
                        }
                    }
                }
                "end" | "end." => {
                    if let Some(top) = stack.pop().flatten() {
                        out.syms[top].end = ln;
                    }
                }
                "if" | "unless" | "while" | "until" | "case" | "begin" | "select" if !closes => stack.push(None),
                _ => {
                    let opens = t.ends_with(" do") || t.contains(" do |") || [" = if ", " = unless ", " = case ", " = begin", " = while "].iter().any(|p| t.contains(p));
                    if opens && !closes {
                        stack.push(None);
                    } else if head.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && rest.starts_with('=') && !matches!(owner_kind, Some("fn" | "method" | "macro")) {
                        sym(out, "const", ident(head), i, owner);
                    }
                }
            }
        }
        let n = lines.len() as u32;
        for s in out.syms.iter_mut() {
            if s.end < s.line {
                s.end = n;
            }
        }
        return;
    }
    // Nim
    let mut open: Vec<(usize, usize)> = Vec::new(); // (indent, sym)
    let mut section: Option<(usize, &str)> = None; // (indent of the `type` / `const` line, which)
    let mut last_code = 1u32;
    for (i, raw) in lines.iter().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let indent = raw.len() - raw.trim_start().len();
        while let Some(&(ind, idx)) = open.last() {
            if indent > ind {
                break;
            }
            out.syms[idx].end = last_code;
            open.pop();
        }
        if section.is_some_and(|(si, _)| indent <= si) {
            section = None;
        }
        last_code = ln;
        let owner = open.last().map(|o| o.1);
        let (head, rest) = t.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((t, ""));
        let mut item = false;
        match head {
            "import" | "include" | "export" | "from" | "using" => {
                if head == "from" {
                    let m = rest.split_whitespace().next().unwrap_or("");
                    if !m.is_empty() {
                        out.imports.push((m.to_string(), ln));
                    }
                } else if head != "using" {
                    // `import a, b/c, std/[x, y]`
                    let mut depth = 0;
                    let mut cur = String::new();
                    let mut parts = Vec::new();
                    for ch in rest.chars() {
                        match ch {
                            '[' => depth += 1,
                            ']' => depth -= 1,
                            ',' if depth == 0 => {
                                parts.push(std::mem::take(&mut cur));
                                continue;
                            }
                            _ => {}
                        }
                        cur.push(ch);
                    }
                    parts.push(cur);
                    for p in parts {
                        let p = p.trim().split(" except ").next().unwrap_or("").trim().to_string();
                        if let Some((pre, inner)) = p.split_once("/[") {
                            for x in inner.trim_end_matches(']').split(',') {
                                out.imports.push((format!("{pre}/{}", x.trim()), ln));
                            }
                        } else if !p.is_empty() {
                            out.imports.push((p.split(" as ").next().unwrap_or("").to_string(), ln));
                        }
                    }
                }
            }
            "proc" | "func" | "method" | "iterator" | "template" | "macro" | "converter" => {
                let name = name_of(rest);
                if !name.is_empty() {
                    let kind = if matches!(head, "template" | "macro") { "macro" } else { "fn" };
                    let i0 = sym(out, kind, name, i, owner);
                    open.push((indent, i0));
                }
            }
            "type" if rest.is_empty() => section = Some((indent, "type")),
            "const" if rest.is_empty() => section = Some((indent, "const")),
            "type" | "const" => item = true,
            _ => {
                item = section.is_some();
            }
        }
        if item {
            let (kw, line_item) = if matches!(head, "type" | "const") && !rest.is_empty() { (head, rest) } else { (section.map(|x| x.1).unwrap_or(""), t) };
            if let Some((lhs, rhs)) = line_item.split_once('=') {
                let name = ident(lhs.trim().trim_end_matches('*'));
                let name = name.split('[').next().unwrap_or("").to_string();
                let rhs = rhs.trim();
                if !name.is_empty() && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
                    if kw == "type" {
                        let kind = if rhs.contains("object") { "class" } else if rhs.starts_with("enum") { "enum" } else if rhs.starts_with("tuple") { "struct" } else if rhs.starts_with("concept") { "trait" } else { "type" };
                        let i0 = sym(out, kind, name, i, owner);
                        if let Some((_, base)) = rhs.split_once(" of ") {
                            let b = ident(base.trim());
                            if !b.is_empty() && b != "RootObj" {
                                out.refs.push(Ref { src: Some(i0), name: b, kind: "extends", line: ln, method: false });
                            }
                        }
                        open.push((indent, i0));
                    } else {
                        sym(out, "const", name, i, owner);
                    }
                }
            }
        }
    }
    for (_, idx) in open {
        out.syms[idx].end = last_code;
    }
}

struct Walk<'a> {
    lang: Lang,
    src: &'a [u8],
    out: &'a mut Parsed,
    /// identifiers passed as arguments or stored in tables: a call later if they name a function of this file
    cand: Vec<(Option<usize>, String, u32)>,
}

/// Rationale comments (`NOTE:`, `HACK:` ...) and decision-record citations (`ADR-0011`, `RFC 793`) inside the text of
/// one comment that starts on line `first`: each becomes a `note` / `cite` symbol under `parent`.
pub(crate) fn note_text(out: &mut Parsed, t: &str, first: u32, parent: Option<usize>) {
    const PREFIXES: [&str; 7] = ["NOTE:", "IMPORTANT:", "HACK:", "WHY:", "RATIONALE:", "TODO:", "FIXME:"];
    for (i, l) in t.lines().enumerate() {
        let line = first + i as u32;
        let body = l.trim().trim_start_matches(['/', '*', '#', ';', '-', '%', '!', '(', '<', ' ']).trim().trim_end_matches(['*', '/', ')', '-', '>']).trim();
        if PREFIXES.iter().any(|p| body.starts_with(p)) {
            out.syms.push(Sym { kind: "note", name: clip(body, 80), line, end: line, sig: clip(body, 200), parent, doc: String::new() });
        }
        // ADR-0011, adr 11, RFC 793: a decision record the code answers to
        let b = body.as_bytes();
        let mut j = 0;
        while j + 3 < b.len() {
            let tag = [b[j].to_ascii_uppercase(), b[j + 1].to_ascii_uppercase(), b[j + 2].to_ascii_uppercase()];
            if (tag == *b"ADR" || tag == *b"RFC") && (j == 0 || !b[j - 1].is_ascii_alphanumeric()) {
                let mut e = j + 3;
                if e < b.len() && (b[e] == b'-' || b[e] == b' ') {
                    e += 1;
                }
                let d0 = e;
                while e < b.len() && b[e].is_ascii_digit() {
                    e += 1;
                }
                if (1..=5).contains(&(e - d0)) && (e == b.len() || !b[e].is_ascii_alphanumeric()) {
                    let num = &body[d0..e];
                    let name = if tag == *b"ADR" { format!("ADR-{num:0>4}") } else { format!("RFC-{num}") };
                    if !out.syms.iter().any(|x| x.kind == "cite" && x.parent == parent && x.name == name) {
                        out.syms.push(Sym { kind: "cite", name, line, end: line, sig: clip(body, 200), parent, doc: String::new() });
                    }
                }
                j = e.max(j + 3);
            } else {
                j += 1;
            }
        }
    }
}

fn clip(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n { one } else { one.chars().take(n - 1).collect::<String>() + "…" }
}

impl Walk<'_> {
    fn text(&self, n: Node) -> &str {
        std::str::from_utf8(&self.src[n.start_byte()..n.end_byte()]).unwrap_or("")
    }

    /// the last plain name of a callee expression: `a::b::c` -> c, `x.y.z` -> z, `f` -> f
    fn tail(&self, n: Node, depth: usize) -> Option<String> {
        if depth > 6 {
            return None;
        }
        let k = n.kind();
        if k.ends_with("identifier") || k == "property_identifier" || k == "field_identifier" || (k == "name" && self.lang == Lang::Php) || (k == "constant" && self.lang == Lang::Ruby) {
            return Some(self.text(n).to_string());
        }
        let spec_lang = spec(self.lang).is_some();
        if spec_lang && (matches!(k, "function" | "method" | "bareword" | "package" | "variable" | "value_name" | "atom" | "name" | "alias" | "command_name" | "message_or_enum_type" | "word" | "symbol" | "sym_lit" | "lower_case_identifier" | "upper_case_identifier") || (k.ends_with("_name") && n.named_child_count() == 0)) {
            return Some(self.text(n).to_string());
        }
        if matches!(k, "user_type" | "generic_name" | "nullable_type" | "named_type" | "optional_type") && let Some(c) = n.named_child(0) {
            return self.tail(c, depth + 1);
        }
        for f in ["name", "field", "property", "attribute", "method"] {
            if let Some(c) = n.child_by_field_name(f) {
                return self.tail(c, depth + 1);
            }
        }
        if spec_lang {
            for f in ["fun", "member", "function", "expr"] {
                if let Some(c) = n.child_by_field_name(f) {
                    return self.tail(c, depth + 1);
                }
            }
            // `a.b.c` without field names (Swift navigation, OCaml value_path, Haskell apply, Scala select): the last part, or the head of an application
            if matches!(k, "apply" | "application_expression" | "call_expression") {
                return self.tail(n.named_child(0)?, depth + 1);
            }
            if let Some(c) = n.named_child(n.named_child_count().saturating_sub(1) as u32) && c.id() != n.id() && n.named_child_count() > 0 {
                return self.tail(c, depth + 1);
            }
        }
        if k == "generic_function" || k == "parenthesized_expression" || k == "await_expression" {
            let c = n.child_by_field_name("function").or_else(|| n.named_child(0))?;
            return self.tail(c, depth + 1);
        }
        None
    }

    /// kind of symbol this node defines, if any
    fn def_kind(&self, n: Node, in_type: bool) -> Option<&'static str> {
        let k = n.kind();
        Some(match self.lang {
            Lang::Rust => match k {
                "function_item" | "function_signature_item" => if in_type { "method" } else { "fn" },
                "struct_item" => "struct",
                "enum_item" => "enum",
                "union_item" => "struct",
                "trait_item" => "trait",
                "impl_item" => "impl",
                "mod_item" => "mod",
                "const_item" => "const",
                "static_item" => "static",
                "type_item" => "type",
                "macro_definition" => "macro",
                _ => return None,
            },
            Lang::Python => match k {
                "function_definition" => if in_type { "method" } else { "fn" },
                "class_definition" => "class",
                _ => return None,
            },
            Lang::Js | Lang::Ts | Lang::Tsx => match k {
                "function_declaration" | "generator_function_declaration" => "fn",
                "class_declaration" | "abstract_class_declaration" => "class",
                "method_definition" | "method_signature" | "abstract_method_signature" => "method",
                "interface_declaration" => "interface",
                "type_alias_declaration" => "type",
                "enum_declaration" => "enum",
                "variable_declarator" => {
                    let v = n.child_by_field_name("value")?;
                    if matches!(v.kind(), "arrow_function" | "function_expression" | "function" | "generator_function") {
                        "fn"
                    } else {
                        return None;
                    }
                }
                _ => return None,
            },
            Lang::Go => match k {
                "function_declaration" => "fn",
                "method_declaration" => "method",
                "type_spec" => match n.child_by_field_name("type").map(|t| t.kind()) {
                    Some("struct_type") => "struct",
                    Some("interface_type") => "interface",
                    _ => "type",
                },
                _ => return None,
            },
            Lang::C => match k {
                "function_definition" => "fn",
                "struct_specifier" if n.child_by_field_name("body").is_some() => "struct",
                "union_specifier" if n.child_by_field_name("body").is_some() => "struct",
                "enum_specifier" if n.child_by_field_name("body").is_some() => "enum",
                "preproc_def" | "preproc_function_def" => "macro",
                _ => return None,
            },
            Lang::Cpp => match k {
                "function_definition" => {
                    let q = self.cpp_decl(n)?.1;
                    if in_type || q { "method" } else { "fn" }
                }
                "class_specifier" if n.child_by_field_name("body").is_some() => "class",
                "struct_specifier" | "union_specifier" if n.child_by_field_name("body").is_some() => "struct",
                "enum_specifier" if n.child_by_field_name("body").is_some() => "enum",
                "namespace_definition" => "mod",
                "preproc_def" | "preproc_function_def" => "macro",
                _ => return None,
            },
            Lang::Java => match k {
                "class_declaration" | "record_declaration" => "class",
                "interface_declaration" | "annotation_type_declaration" => "interface",
                "enum_declaration" => "enum",
                "method_declaration" | "constructor_declaration" => if in_type { "method" } else { "fn" },
                _ => return None,
            },
            Lang::Bash => match k {
                "function_definition" => "fn",
                _ => return None,
            },
            Lang::Gd => match k {
                "function_definition" => if in_type { "method" } else { "fn" },
                "class_definition" => "class",
                "signal_statement" => "signal",
                "enum_definition" => "enum",
                "const_statement" if n.parent().is_some_and(|p| matches!(p.kind(), "source" | "class_body")) => "const",
                _ => return None,
            },
            Lang::Cs => match k {
                "class_declaration" | "record_declaration" | "record_struct_declaration" => "class",
                "interface_declaration" => "interface",
                "struct_declaration" => "struct",
                "enum_declaration" => "enum",
                "delegate_declaration" => "type",
                "namespace_declaration" | "file_scoped_namespace_declaration" => "mod",
                "method_declaration" | "constructor_declaration" | "local_function_statement" => if in_type { "method" } else { "fn" },
                _ => return None,
            },
            Lang::Ruby => match k {
                "class" => "class",
                "module" => "mod",
                "method" | "singleton_method" => if in_type { "method" } else { "fn" },
                _ => return None,
            },
            Lang::Php => match k {
                "class_declaration" => "class",
                "interface_declaration" => "interface",
                "trait_declaration" => "trait",
                "enum_declaration" => "enum",
                "namespace_definition" => "mod",
                "method_declaration" => "method",
                "function_definition" => "fn",
                _ => return None,
            },
            Lang::Kotlin => match k {
                "class_declaration" => {
                    let mut c = n.walk();
                    let kw = n.children(&mut c).any(|x| !x.is_named() && x.kind() == "interface");
                    let en = n.children(&mut c).find(|x| x.kind() == "modifiers").is_some_and(|m| self.text(m).contains("enum"));
                    if kw { "interface" } else if en { "enum" } else { "class" }
                }
                "object_declaration" => "class",
                "type_alias" => "type",
                "function_declaration" => if in_type { "method" } else { "fn" },
                _ => return None,
            },
            Lang::Lua => match k {
                "function_declaration" => match n.child_by_field_name("name").map(|x| x.kind()) {
                    Some("identifier") => "fn",
                    Some(_) => "method",
                    None => return None,
                },
                _ => return None,
            },
            Lang::Sql | Lang::Markdown => return None,
            Lang::Elixir => {
                if k != "call" {
                    return None;
                }
                match self.text(n.child_by_field_name("target")?) {
                    "defmodule" => "class",
                    "defprotocol" => "trait",
                    "defimpl" => "impl",
                    "def" | "defp" | "defmacro" | "defmacrop" | "defguard" | "defdelegate" => if in_type { "method" } else { "fn" },
                    _ => return None,
                }
            }
            Lang::R => {
                let rhs = n.child_by_field_name("rhs").filter(|_| k == "binary_operator")?;
                if rhs.kind() != "function_definition" || n.child_by_field_name("lhs")?.kind() != "identifier" {
                    return None;
                }
                "fn"
            }
            Lang::Hcl => {
                if k != "block" {
                    return None;
                }
                match self.text(n.named_child(0).filter(|c| c.kind() == "identifier")?) {
                    "resource" | "data" => "struct",
                    "module" | "provider" => "mod",
                    "variable" | "output" | "locals" => "const",
                    _ => return None,
                }
            }
            Lang::Nix => {
                if k != "binding" || n.child_by_field_name("expression")?.kind() != "function_expression" {
                    return None;
                }
                "fn"
            }
            Lang::Julia if k == "assignment" => {
                if n.named_child(0)?.kind() != "call_expression" {
                    return None;
                }
                "fn"
            }
            Lang::Pascal if k == "declType" => {
                let t = n.child_by_field_name("type")?;
                match t.kind() {
                    "declClass" => if (0..t.child_count()).any(|i| t.child(i as u32).is_some_and(|c| c.kind() == "kRecord")) { "struct" } else { "class" },
                    "declIntf" => "interface",
                    "type" if t.named_child(0).is_some_and(|c| c.kind() == "declEnum") => "enum",
                    _ => "type",
                }
            }
            Lang::Pascal if k == "defProc" => if n.child_by_field_name("header").and_then(|h| h.child_by_field_name("name")).is_some_and(|x| x.kind() == "genericDot") { "method" } else { "fn" },
            // a method declared inside a class body; the forward declarations of a unit are skipped, the body is the symbol
            Lang::Pascal if k == "declProc" => {
                if in_type && n.parent().is_some_and(|p| p.kind() == "declIntf") { "method" } else { return None }
            }
            // `const P = struct {...}` is how Zig declares a type
            Lang::Zig if k == "variable_declaration" => {
                let mut c = n.walk();
                let kind = n.named_children(&mut c).find_map(|x| match x.kind() {
                    "struct_declaration" | "union_declaration" => Some("struct"),
                    "enum_declaration" => Some("enum"),
                    "opaque_declaration" => Some("type"),
                    _ => None,
                })?;
                kind
            }
            // `@interface P (Cat)` adds to P; it is not a second class
            Lang::Objc if k == "class_interface" && n.child_by_field_name("category").is_some() => "impl",
            Lang::Json if k == "pair" => if self.data_key(n).is_some() { "section" } else { return None },
            Lang::Yaml if k == "block_mapping_pair" => if self.data_key(n).is_some() { "section" } else { return None },
            Lang::Racket | Lang::Scheme => self.lisp_def(n)?.0,
            Lang::Lisp if k == "list_lit" => self.lisp_def(n)?.0,
            Lang::Elisp if k == "list" => self.lisp_def(n)?.0,
            // every `if` and `let` is a special_form too: only the variable definitions are symbols
            Lang::Elisp if k == "special_form" => {
                let t = self.text(n);
                if t.starts_with("(defvar") || t.starts_with("(defconst") { "const" } else { return None }
            }
            l => {
                let mut kind = spec(l)?.defs.iter().find(|d| d.0 == k)?.1;
                if l == Lang::Haskell && k == "function" && n.child_by_field_name("match").is_none() {
                    return None; // the `a -> b` in a type signature has the same node kind
                }
                if matches!(l, Lang::Ocaml | Lang::Mli) && k == "let_binding" && !(0..n.named_child_count()).any(|i| n.named_child(i as u32).is_some_and(|c| c.kind() == "parameter")) {
                    return None; // a plain value, not a function
                }
                if l == Lang::Swift && k == "class_declaration" && n.child_by_field_name("body").is_some_and(|b| b.kind() == "enum_class_body") {
                    kind = "enum";
                }
                if kind == "fn" && in_type { "method" } else { kind }
            }
        })
    }

    /// C++ function name and whether it is written `Class::name`, from the declarator chain
    fn cpp_decl(&self, n: Node) -> Option<(String, bool)> {
        let mut d = n.child_by_field_name("declarator")?;
        for _ in 0..10 {
            match d.kind() {
                "identifier" | "field_identifier" | "destructor_name" | "operator_name" => return Some((self.text(d).to_string(), false)),
                "qualified_identifier" => return Some((self.text(d.child_by_field_name("name")?).to_string(), true)),
                _ => d = d.child_by_field_name("declarator").or_else(|| d.named_child(0))?,
            }
        }
        None
    }

    /// the defined name for a language that has only a `Spec`: the `name` field, or the first identifier found by
    /// looking into signatures and declarators
    /// A Lisp-family list: its head symbol and the nodes after it.
    fn lisp_form<'a>(&self, n: Node<'a>) -> Option<(String, Vec<Node<'a>>)> {
        let want = if self.lang == Lang::Lisp { "list_lit" } else { "list" };
        if n.kind() != want {
            return None;
        }
        let mut c = n.walk();
        let kids: Vec<Node> = n.named_children(&mut c).collect();
        let head = kids.first().filter(|h| matches!(h.kind(), "symbol" | "sym_lit"))?;
        Some((self.text(*head).to_lowercase(), kids[1..].to_vec()))
    }

    /// (kind, name) of a `(define (f x) ...)`, `(define x 1)`, `(struct p (x y))`, `(defclass c ...)` style form.
    fn lisp_def(&self, n: Node) -> Option<(&'static str, String)> {
        let (head, rest) = self.lisp_form(n)?;
        let kind = match head.as_str() {
            "define" | "define-values" | "defgeneric" | "defmethod" | "cl-defun" | "cl-defgeneric" | "cl-defmethod" | "defsubst" | "cl-defsubst" | "define-minor-mode" | "define-derived-mode" | "define-globalized-minor-mode" | "define-generic-mode" | "define/contract" | "define/public" | "define/private" | "define/override" => "fn",
            "define-syntax" | "define-syntax-rule" | "defmacro" | "cl-defmacro" | "define-inline" | "define-compiler-macro" => "macro",
            "struct" | "define-struct" | "define-record-type" | "defstruct" | "cl-defstruct" => "struct",
            "defclass" | "define-class" | "cl-defclass" => "class",
            "defvar" | "defparameter" | "defconstant" | "defconst" | "define-constant" | "defcustom" | "defgroup" | "defface" | "defvar-local" | "define-const" => "const",
            _ => return None,
        };
        let first = *rest.first()?;
        let sym = |x: Node| matches!(x.kind(), "symbol" | "sym_lit").then(|| self.text(x).to_string());
        let (kind, name) = if matches!(first.kind(), "list" | "list_lit") {
            let mut c = first.walk();
            let h = first.named_children(&mut c).next()?;
            (kind, sym(h)?)
        } else {
            let k = if head == "define" { "const" } else { kind };
            (k, sym(first)?)
        };
        Some((kind, name))
    }

    /// Dotted key path of a JSON / YAML pair, when it is a top-level or shallow key worth a symbol.
    /// Deep keys and anything past the cap stay out so a big data file does not flood the graph.
    fn data_key(&self, n: Node) -> Option<String> {
        const MAX_DEPTH_KEYS: usize = 3;
        const MAX_KEYS: usize = 300;
        if self.out.syms.len() >= MAX_KEYS {
            return None;
        }
        let kind = n.kind();
        let mut parts = Vec::new();
        let mut cur = Some(n);
        while let Some(x) = cur {
            if x.kind() == kind {
                let key = x.child_by_field_name("key")?;
                let t = self.text(key).trim().trim_matches(['"', '\'']).to_string();
                if t.is_empty() || t.len() > 80 || t.contains('\n') {
                    return None;
                }
                parts.push(t);
            }
            cur = x.parent();
        }
        if parts.len() > MAX_DEPTH_KEYS {
            return None;
        }
        parts.reverse();
        Some(parts.join("."))
    }

    /// HTML, Vue and Svelte: components and custom elements are calls, event handlers call the function they
    /// name, `src` / `href` of scripts and stylesheets are imports, `id`s are sections, and the `<script>` and
    /// `<style>` bodies are parsed again as JS / TS / CSS.
    fn markup(&mut self, n: Node, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match n.kind() {
            "comment" => self.note(n, None),
            "start_tag" | "self_closing_tag" => self.tag(n),
            // Astro: the code between the `---` fences
            "frontmatter_js_block" => self.embed(n, Lang::Ts),
            _ => {}
        }
        if matches!(n.kind(), "script_element" | "style_element") {
            let mut c = n.walk();
            let kids: Vec<Node> = n.children(&mut c).collect();
            let attrs: Vec<(String, String)> = kids.iter().find(|x| x.kind() == "start_tag").map(|t| self.attrs(*t)).unwrap_or_default();
            let get = |k: &str| attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str());
            let sub = if n.kind() == "style_element" {
                matches!(get("lang"), None | Some("css" | "postcss")).then_some(Lang::Css)
            } else {
                Some(match (get("lang"), get("type")) {
                    (Some("ts" | "typescript"), _) | (_, Some("text/typescript")) => Lang::Ts,
                    (Some("tsx"), _) => Lang::Tsx,
                    _ => Lang::Js,
                })
            };
            if let (Some(sub), Some(raw)) = (sub, kids.iter().find(|x| x.kind() == "raw_text")) {
                self.embed(*raw, sub);
            }
        }
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            self.markup(ch, depth + 1);
        }
    }

    /// (name, value) of the attributes of a start tag, quotes and braces removed
    fn attrs(&self, tag: Node) -> Vec<(String, String)> {
        let mut c = tag.walk();
        tag.named_children(&mut c)
            .filter(|a| matches!(a.kind(), "attribute" | "directive_attribute"))
            .map(|a| {
                let t = self.text(a);
                let (k, v) = t.split_once('=').unwrap_or((t, ""));
                (k.trim().to_string(), v.trim().trim_matches(['"', '\'', '{', '}']).trim().to_string())
            })
            .collect()
    }

    fn tag(&mut self, t: Node) {
        let line = t.start_position().row as u32 + 1;
        let mut c = t.walk();
        let Some(name) = t.named_children(&mut c).find(|x| x.kind() == "tag_name").map(|x| self.text(x).to_string()) else { return };
        // `<Child />` and `<my-widget>` are uses of a component, plain tags are not
        if name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) || name.contains('-') {
            self.out.refs.push(Ref { src: None, name: name.clone(), kind: "calls", line, method: false });
        }
        for (k, v) in self.attrs(t) {
            if k == "id" && !v.is_empty() && v.len() < 80 && !v.contains(['{', ' ']) && self.out.syms.len() < 400 {
                self.out.syms.push(Sym { kind: "section", name: format!("#{v}"), line, end: line, sig: clip(&format!("<{name} id=\"{v}\">"), 200), parent: None, doc: String::new() });
            } else if (k == "src" && name == "script") || (k == "href" && name == "link") {
                if !v.is_empty() {
                    self.out.imports.push((v, line));
                }
            } else if k.starts_with("on:") || k.starts_with('@') || k.starts_with("v-on:") || (k.len() > 2 && k.starts_with("on") && k.bytes().all(|b| b.is_ascii_lowercase())) {
                let f: String = v.chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')).collect();
                let f = f.rsplit('.').next().unwrap_or("").to_string();
                if !f.is_empty() && !f.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    self.out.refs.push(Ref { src: None, name: f, kind: "calls", line, method: false });
                }
            }
        }
    }

    /// XML, MSBuild projects (`.csproj`) and XAML: `x:Class` is a class, named elements are sections, event
    /// attributes call the handler, `Include` / `Source` / `Project` point at other files or packages.
    fn xml(&mut self, n: Node, cls: Option<usize>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let mut cls = cls;
        match n.kind() {
            "Comment" => self.note(n, None),
            "element" => {
                let mut c = n.walk();
                if let Some(tag) = n.named_children(&mut c).find(|x| matches!(x.kind(), "STag" | "EmptyElemTag")) {
                    cls = self.xml_tag(tag, cls);
                }
            }
            _ => {}
        }
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            self.xml(ch, cls, depth + 1);
        }
    }

    /// the class this element opens, if it has `x:Class`; otherwise the class it is inside
    fn xml_tag(&mut self, tag: Node, cls: Option<usize>) -> Option<usize> {
        const HANDLERS: &[&str] = &["Click", "DoubleClick", "Loaded", "Unloaded", "Closed", "Closing", "Checked", "Unchecked", "TextChanged", "SelectionChanged", "MouseDown", "MouseUp", "MouseEnter", "MouseLeave", "KeyDown", "KeyUp", "Tapped", "PointerPressed", "ValueChanged", "Activated", "Initialized", "Opened"];
        let line = tag.start_position().row as u32 + 1;
        let mut c = tag.walk();
        let name = tag.named_children(&mut c).find(|x| x.kind() == "Name").map(|x| self.text(x).to_string()).unwrap_or_default();
        let mut c = tag.walk();
        let attrs: Vec<(String, String)> = tag
            .named_children(&mut c)
            .filter(|a| a.kind() == "Attribute")
            .filter_map(|a| {
                let mut c2 = a.walk();
                let k = a.named_children(&mut c2).find(|x| x.kind() == "Name").map(|x| self.text(x).to_string())?;
                let v = a.named_children(&mut c2).find(|x| x.kind() == "AttValue").map(|x| self.text(x).trim_matches(['"', '\'']).to_string())?;
                Some((k, v))
            })
            .collect();
        let mut cls = cls;
        for (k, v) in &attrs {
            if v.is_empty() || v.len() > 200 {
                continue;
            }
            if matches!(k.as_str(), "x:Class" | "Class") && cls.is_none() {
                self.out.syms.push(Sym { kind: "class", name: v.clone(), line, end: line, sig: clip(&format!("<{name} {k}=\"{v}\">"), 200), parent: None, doc: String::new() });
                cls = Some(self.out.syms.len() - 1);
            }
        }
        for (k, v) in attrs {
            if v.is_empty() || v.len() > 200 {
                continue;
            }
            let plain = !v.contains(['{', '*', '\n']);
            if matches!(k.as_str(), "x:Name" | "Name" | "x:Key" | "id" | "android:id") && plain && v.len() < 80 && self.out.syms.len() < 400 {
                self.out.syms.push(Sym { kind: "section", name: v.clone(), line, end: line, sig: clip(&format!("<{name} {k}=\"{v}\">"), 200), parent: cls, doc: String::new() });
            } else if matches!(k.as_str(), "Include" | "Update" | "Source" | "Project" | "Sdk" | "href" | "src") && plain && !matches!(name.as_str(), "Compile" | "Content" | "None" | "EmbeddedResource") {
                self.out.imports.push((v.split(',').next().unwrap_or(&v).trim().to_string(), line));
            } else if HANDLERS.contains(&k.as_str()) && plain && v.chars().all(|c| c.is_alphanumeric() || c == '_') {
                self.out.refs.push(Ref { src: cls, name: v, kind: "calls", line, method: false });
            }
        }
        // `<local:Gauge/>`: a control of the project, not of the framework
        if let Some((pre, local)) = name.split_once(':')
            && !matches!(pre, "x" | "d" | "mc" | "sys")
        {
            self.out.refs.push(Ref { src: cls, name: local.to_string(), kind: "calls", line, method: false });
        }
        cls
    }

    /// EJS: the text between the tags is blanked (newlines kept, so lines stay right), what is left is JS
    fn ejs(&mut self, root: Node) {
        let mut codes = Vec::new();
        let mut stack = vec![root];
        while let Some(x) = stack.pop() {
            if x.kind() == "code" {
                codes.push((x.start_byte(), x.end_byte()));
                continue;
            }
            let mut c = x.walk();
            let kids: Vec<Node> = x.named_children(&mut c).collect();
            stack.extend(kids.into_iter().rev());
        }
        let mut buf: Vec<u8> = self.src.iter().map(|&b| if b == b'\n' { b } else { b' ' }).collect();
        let mut prev_end = None;
        for (a, b) in codes {
            // `<%= a %><%= b %>` must not run together
            if let Some(e) = prev_end.filter(|e| *e < buf.len() && buf[*e] != b'\n') {
                buf[e] = b';';
            }
            buf[a..b].copy_from_slice(&self.src[a..b]);
            prev_end = Some(b);
            let code = String::from_utf8_lossy(&self.src[a..b]).into_owned();
            if let Some(i) = code.find("include(") {
                let rest = &code[i + 8..];
                if let Some(q) = rest.chars().next().filter(|q| matches!(q, '\'' | '"')) {
                    if let Some(end) = rest[1..].find(q) {
                        self.out.imports.push((rest[1..1 + end].to_string(), tag_line(self.src, a)));
                    }
                }
            }
        }
        self.embed_bytes(&buf, 0, Lang::Js);
        self.out.refs.retain(|r| r.name != "include");
    }

    /// parse the text of `raw` as `sub` and merge the result, moving its lines to where the text sits in the file
    fn embed(&mut self, raw: Node, sub: Lang) {
        let body = &self.src[raw.start_byte()..raw.end_byte()];
        self.embed_bytes(body, raw.start_position().row as u32, sub);
    }

    fn embed_bytes(&mut self, body: &[u8], base: u32, sub: Lang) {
        if body.iter().all(|b| b.is_ascii_whitespace()) {
            return;
        }
        let p = parse(sub, body, "");
        let off = self.out.syms.len();
        for mut s in p.syms {
            s.line += base;
            s.end += base;
            s.parent = s.parent.map(|x| x + off);
            self.out.syms.push(s);
        }
        for mut r in p.refs {
            r.src = r.src.map(|x| x + off);
            r.line += base;
            self.out.refs.push(r);
        }
        for (name, line) in p.imports {
            self.out.imports.push((name, line + base));
        }
        for mut m in p.members {
            m.owner += off;
            m.line += base;
            self.out.members.push(m);
        }
        for mut t in p.types {
            t.src = t.src.map(|x| x + off);
            t.line += base;
            self.out.types.push(t);
        }
    }

    /// (name, base) of a Julia `struct Name <: Base` / `abstract type Name <: Base end`; type parameters are cut
    fn julia_head(&self, n: Node) -> Option<(String, Option<String>)> {
        let mut c = n.walk();
        let h = n.named_children(&mut c).find(|x| x.kind() == "type_head")?;
        let first = h.named_child(0)?;
        let cut = |x: Node| self.text(x).split('{').next().unwrap_or("").trim().to_string();
        if first.kind() == "binary_expression" && first.named_child_count() >= 2 {
            let last = first.named_child(first.named_child_count() as u32 - 1)?;
            Some((cut(first.named_child(0)?), Some(cut(last))))
        } else {
            Some((cut(first), None))
        }
    }

    fn pascal_owner(&self, n: Node) -> Option<usize> {
        let lhs = n.child_by_field_name("header")?.child_by_field_name("name").filter(|x| x.kind() == "genericDot")?.child_by_field_name("lhs")?;
        let want = self.text(lhs);
        self.out.syms.iter().rposition(|s| s.name == want && matches!(s.kind, "class" | "struct" | "interface"))
    }

    /// Name of a hardware-description unit or subprogram: the first plain identifier of its header, not
    /// of the port list, the return type or the body.
    fn hdl_name(&self, n: Node, depth: usize) -> Option<String> {
        if n.kind() == "simple_identifier" {
            return Some(self.text(n).to_string());
        }
        if depth > 8 {
            return None;
        }
        let mut c = n.walk();
        for ch in n.named_children(&mut c) {
            let k = ch.kind();
            if ["data_type", "port", "statement", "item", "expression", "declaration", "parameter", "instantiation"].iter().any(|s| k.contains(s)) && depth > 0 {
                continue;
            }
            if let Some(x) = self.hdl_name(ch, depth + 1) {
                return Some(x);
            }
        }
        None
    }

    fn spec_name(&self, n: Node, depth: usize) -> Option<String> {
        if depth > 6 {
            return None;
        }
        match self.lang {
            Lang::Json | Lang::Yaml if matches!(n.kind(), "pair" | "block_mapping_pair") => return self.data_key(n),
            Lang::Sv | Lang::Verilog => return self.hdl_name(n, 0),
            Lang::Fortran if matches!(n.kind(), "module" | "submodule" | "program" | "function" | "subroutine" | "derived_type_definition") => {
                // the name sits in the `*_statement` that opens the unit
                let want = if n.kind() == "derived_type_definition" { "derived_type_statement".to_string() } else { format!("{}_statement", n.kind()) };
                let mut c = n.walk();
                let st = n.named_children(&mut c).find(|x| x.kind() == want)?;
                return self.spec_name(st, depth + 1);
            }
            Lang::Fsharp if n.kind() == "property_or_ident" => return Some(self.text(n.child_by_field_name("method").or_else(|| n.named_child(0))?).to_string()),
            Lang::Julia if matches!(n.kind(), "struct_definition" | "abstract_definition" | "primitive_definition") => return self.julia_head(n).map(|h| h.0),
            Lang::Zig if n.kind() == "test_declaration" => {
                let mut c = n.walk();
                let t = n.named_children(&mut c).find(|x| x.kind() == "string")?;
                return Some(format!("test {}", self.text(t).trim_matches('"')));
            }
            Lang::Haskell if n.kind() == "instance" => {
                // `instance Shape P`: named by the type it is written for
                let mut c = n.walk();
                let p = n.named_children(&mut c).find(|x| x.kind() == "type_patterns")?;
                return self.tail(p.named_child(0)?, 0);
            }
            Lang::Elm if n.kind() == "function_declaration_left" => return Some(self.text(n.named_child(0)?).to_string()),
            Lang::Pascal if n.kind() == "genericDot" => return Some(self.text(n.child_by_field_name("rhs")?).to_string()),
            Lang::Elixir => {
                // `def name(args) do` / `defmodule Mod do`: the name is in the first argument
                let mut c0 = n.walk();
                // `defimpl Proto, for: Type` is the implementation for Type
                if n.child_by_field_name("target").is_some_and(|t| self.text(t) == "defimpl")
                    && let Some(a) = n.named_children(&mut c0).find(|x| x.kind() == "arguments")
                {
                    let mut c1 = a.walk();
                    for kw in a.named_children(&mut c1).filter(|x| x.kind() == "keywords") {
                        let mut c2 = kw.walk();
                        for pr in kw.named_children(&mut c2) {
                            if pr.child_by_field_name("key").is_some_and(|k| self.text(k).trim() == "for:")
                                && let Some(v) = pr.child_by_field_name("value")
                            {
                                return Some(self.text(v).to_string());
                            }
                        }
                    }
                }
                let mut c0 = n.walk();
                let a = n.named_children(&mut c0).find(|x| x.kind() == "arguments")?.named_child(0)?;
                let a = if a.kind() == "call" { a.child_by_field_name("target")? } else if a.kind() == "binary_operator" { a.named_child(0).map(|x| if x.kind() == "call" { x.child_by_field_name("target").unwrap_or(x) } else { x })? } else { a };
                return Some(self.text(a).to_string());
            }
            Lang::Hcl => {
                let mut c = n.walk();
                let labels: Vec<String> = n.named_children(&mut c).filter(|x| x.kind() == "string_lit").map(|x| self.text(x).trim_matches('"').to_string()).collect();
                let kw = self.text(n.named_child(0)?);
                return match (kw, labels.len()) {
                    ("resource" | "data", 2) => Some(format!("{}.{}", labels[0], labels[1])),
                    ("locals", _) => Some("locals".into()),
                    (_, 0) => None,
                    _ => Some(labels[0].clone()),
                };
            }
            Lang::R => return Some(self.text(n.child_by_field_name("lhs")?).to_string()),
            Lang::Luau if n.kind() == "function_declaration" => return self.tail(n.child_by_field_name("name")?, 0),
            Lang::Pascal if n.kind() == "defProc" => return self.spec_name(n.child_by_field_name("header")?, depth + 1),
            Lang::Make if n.kind() == "rule" => {
                let mut c = n.walk();
                let t = n.named_children(&mut c).find(|x| x.kind() == "targets")?;
                return Some(self.text(t.named_child(0)?).to_string());
            }
            Lang::Css => return Some(self.text(n.child_by_field_name("selectors").or_else(|| n.named_child(0))?).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect()),
            Lang::Cmake => {
                let mut c = n.walk();
                let a = n.named_children(&mut c).find(|x| x.kind() == "argument_list")?;
                return Some(self.text(a.named_child(0)?).to_string());
            }
            Lang::Lisp if n.kind() == "defun" => {
                let mut c = n.walk();
                let h = n.named_children(&mut c).find(|x| x.kind() == "defun_header")?;
                return Some(self.text(h.child_by_field_name("function_name")?).to_string());
            }
            Lang::Elisp if n.kind() == "list" => return self.lisp_def(n).map(|d| d.1),
            Lang::Racket | Lang::Scheme | Lang::Lisp => return self.lisp_def(n).map(|d| d.1),
            Lang::Nix => return Some(self.text(n.child_by_field_name("attrpath")?).rsplit('.').next()?.trim_matches('"').to_string()),
            _ => {}
        }
        const IDENT: &[&str] = &["identifier", "simple_identifier", "type_identifier", "name", "variable", "value_name", "module_name", "alias", "atom", "constant", "type_constructor", "symbol", "sym_lit", "word", "lower_case_identifier", "upper_case_identifier", "bare_key", "bareword", "package"];
        let leaf = |x: Node| IDENT.contains(&x.kind()) || (x.kind().ends_with("_name") && x.named_child_count() == 0);
        if let Some(x) = n.child_by_field_name("name") {
            return if leaf(x) { Some(self.text(x).to_string()) } else { self.spec_name(x, depth + 1) };
        }
        for f in ["signature", "declarator", "pattern", "clause"] {
            if let Some(x) = n.child_by_field_name(f) {
                return if leaf(x) { Some(self.text(x).to_string()) } else { self.spec_name(x, depth + 1) };
            }
        }
        let mut c = n.walk();
        for x in n.named_children(&mut c) {
            if leaf(x) {
                return Some(self.text(x).to_string());
            }
            if matches!(x.kind(), "signature" | "type_head" | "call_expression" | "function_signature" | "function_declarator" | "function_clause" | "module_binding" | "message_name" | "enum_name" | "service_name" | "rpc_name" | "class_name" | "function_declaration_left" | "fragment_name" | "type_name" | "method_or_prop_defn" | "member_signature") {
                return self.spec_name(x, depth + 1);
            }
        }
        None
    }

    /// Lisp-family forms: a call is a list whose head is a symbol that no special form, definition or
    /// binding position explains; imports are `require` / `load` / `import` style heads.
    fn lisp_pass(&mut self, n: Node, nc: Option<usize>) {
        let k = n.kind();
        let line = n.start_position().row as u32 + 1;
        // `#'helper` passed as a value: the function is used, not invoked here
        if k == "function_quote" && let Some(s) = n.named_child(0).filter(|s| s.kind() == "symbol") {
            self.out.refs.push(Ref { src: nc, name: self.text(s).to_string(), kind: "calls", line, method: false });
            return;
        }
        let pkg_head = n.kind() == "list_lit" && n.named_child(0).is_some_and(|h| h.kind() == "package_lit");
        let Some((head, rest)) = self.lisp_form(n).or_else(|| {
            // `(asdf:load-system :x)`: the head is a package_lit
            let h = n.named_child(0).filter(|h| pkg_head && h.kind() == "package_lit")?;
            let sym = h.child_by_field_name("symbol")?;
            let mut c = n.walk();
            Some((self.text(sym).to_lowercase(), n.named_children(&mut c).skip(1).collect()))
        }) else { return };
        if matches!(head.as_str(), "require" | "load" | "load-file" | "load-library" | "use-package" | "autoload" | "import" | "include" | "load-system" | "quickload" | "ql:quickload" | "dynamic-require" | "lazy-require" | "require-for-syntax") {
            let mut found = Vec::new();
            for a in rest.iter().take(if head == "import" || head == "require" || head == "include" { 64 } else { 1 }) {
                self.lisp_module(*a, &mut found, 0);
            }
            for f in found {
                self.out.imports.push((f, line));
            }
            return;
        }
        if let Some(me) = nc.filter(|_| self.lisp_def(n).is_some()) {
            let sym = |x: &Node| matches!(x.kind(), "symbol" | "sym_lit" | "kwd_symbol").then(|| self.text(*x).to_string());
            let mut supers: Vec<String> = Vec::new();
            match head.as_str() {
                "struct" | "define-struct" => supers.extend(rest.get(1).and_then(sym)),
                "defclass" | "cl-defclass" | "define-class" => {
                    if let Some(l) = rest.get(1).filter(|l| matches!(l.kind(), "list" | "list_lit")) {
                        let mut c = l.walk();
                        supers.extend(l.named_children(&mut c).filter_map(|x| sym(&x)));
                    }
                }
                "defstruct" | "cl-defstruct" => {
                    // (defstruct (child (:include base)) a b)
                    if let Some(l) = rest.first().filter(|l| matches!(l.kind(), "list" | "list_lit")) {
                        let mut c = l.walk();
                        for opt in l.named_children(&mut c).filter(|o| matches!(o.kind(), "list" | "list_lit")) {
                            let mut c2 = opt.walk();
                            let kids: Vec<Node> = opt.named_children(&mut c2).collect();
                            if kids.first().is_some_and(|h| self.text(*h).trim_start_matches(':').eq_ignore_ascii_case("include")) {
                                supers.extend(kids.get(1).and_then(sym));
                            }
                        }
                    }
                }
                _ => {}
            }
            for (i, s) in supers.into_iter().enumerate() {
                self.out.refs.push(Ref { src: Some(me), name: s.trim_start_matches(':').to_string(), kind: if i == 0 { "extends" } else { "implements" }, line, method: false });
            }
        }
        if self.lisp_def(n).is_some() || LISP_FORMS.contains(&head.as_str()) {
            return;
        }
        // a quoted list is data
        let mut up = n.parent();
        while let Some(p) = up {
            if matches!(p.kind(), "quote" | "quoting_lit" | "defun_header") {
                return;
            }
            up = p.parent();
        }
        if let Some(p) = n.parent() {
            if p.child_by_field_name("parameters").is_some_and(|x| x.id() == n.id()) {
                return;
            }
            // `(let ((a 1)) ...)` in Elisp is a special_form whose first child holds the bindings
            if p.kind() == "list" && p.parent().is_some_and(|g| g.kind() == "special_form" && g.named_child(0).is_some_and(|f| f.id() == p.id()) && (self.text(g).starts_with("(let") || self.text(g).starts_with("(condition-case") || self.text(g).starts_with("(dolist") || self.text(g).starts_with("(dotimes"))) {
                return;
            }
            if let Some((ph, prest)) = self.lisp_form(p) {
                let idx = prest.iter().position(|x| x.id() == n.id());
                let binds = matches!(ph.as_str(), "let" | "let*" | "letrec" | "letrec*" | "let-values" | "let*-values" | "do" | "flet" | "labels" | "define-values" | "parameterize" | "with-handlers" | "for" | "for/list" | "for/fold" | "for/and" | "for/or" | "for/sum" | "for/vector" | "for*" | "let-syntax");
                let defs = matches!(ph.as_str(), "define" | "defun" | "defmacro" | "lambda" | "λ" | "define-syntax-rule" | "define-syntax" | "defmethod" | "defgeneric" | "cl-defun" | "cl-defmacro" | "cl-defmethod" | "case-lambda" | "define/public" | "define/private" | "define/override" | "define/contract");
                let clauses = matches!(ph.as_str(), "cond" | "case" | "match" | "match-define" | "case-lambda" | "condition-case" | "pcase" | "handler-case" | "syntax-rules" | "syntax-case" | "struct" | "define-struct" | "defstruct" | "cl-defstruct" | "define-record-type" | "defclass" | "provide" | "export" | "all-defined-out" | "import" | "require" | "only-in" | "except-in" | "rename-in" | "prefix-in" | "for-syntax" | "include" | "load" | "defpackage" | "define-library");
                // a named let `(let loop ((i 0)) ...)` has its bindings one place later
                let named = prest.first().is_some_and(|f| matches!(f.kind(), "symbol" | "sym_lit"));
                let bind_at = if ph == "let" && named { 1 } else { 0 };
                if clauses || (defs && idx == Some(0)) || (binds && idx == Some(bind_at)) {
                    return;
                }
            }
            // each binding `(name init)` of a binding list
            if let Some((gh, grest)) = p.parent().and_then(|g| self.lisp_form(g)) && matches!(gh.as_str(), "let" | "let*" | "letrec" | "letrec*" | "let-values" | "do" | "flet" | "labels" | "parameterize") {
                let named = gh == "let" && grest.first().is_some_and(|f| matches!(f.kind(), "symbol" | "sym_lit"));
                if grest.iter().position(|x| x.id() == p.id()) == Some(if named { 1 } else { 0 }) {
                    return;
                }
            }
        }
        let (name, method) = if pkg_head { (head, true) } else { (self.text(n.named_child(0).unwrap_or(n)).to_string(), false) };
        if name.is_empty() || name.starts_with([':', '#', '\'', '"']) {
            return;
        }
        self.out.refs.push(Ref { src: nc, name, kind: "calls", line, method });
    }

    /// module names named by one argument of a require-like form
    fn lisp_module(&self, a: Node, out: &mut Vec<String>, depth: usize) {
        let clean = |t: &str| t.trim_matches(['\'', '"', ':', '#']).to_string();
        match a.kind() {
            "symbol" | "sym_lit" | "string" | "str_lit" => {
                let t = clean(self.text(a));
                if !t.is_empty() && !t.starts_with('(') {
                    out.push(t);
                }
            }
            "kwd_lit" => out.push(clean(self.text(a))),
            "quote" | "quoting_lit" | "function_quote" => {
                if let Some(x) = a.named_child(0) {
                    self.lisp_module(x, out, depth + 1);
                }
            }
            "list" | "list_lit" if depth < 3 => {
                let mut c = a.walk();
                let kids: Vec<Node> = a.named_children(&mut c).collect();
                let Some(h) = kids.first() else { return };
                let hd = self.text(*h).to_lowercase();
                match hd.as_str() {
                    // Racket: (only-in M x) (prefix-in p: M) (for-syntax M) (lib "x") (file "x")
                    "only-in" | "except-in" | "rename-in" | "for-syntax" | "for-label" | "for-meta" | "for-template" | "lib" | "file" | "planet" | "submod" | "all-except" | "combine-in" | "relative-in" | "quote" | "function" => {
                        for x in kids.iter().skip(1).take(if hd == "combine-in" { 32 } else { 1 }) {
                            self.lisp_module(*x, out, depth + 1);
                        }
                    }
                    "prefix-in" | "prefix" => {
                        if let Some(x) = kids.get(2) {
                            self.lisp_module(*x, out, depth + 1);
                        }
                    }
                    _ if a.kind() == "list_lit" && matches!(hd.as_str(), "list") => {
                        for x in kids.iter().skip(1) {
                            self.lisp_module(*x, out, depth + 1);
                        }
                    }
                    // Scheme R7RS library name: (scheme base) -> scheme/base
                    _ if !kids.iter().any(|x| matches!(x.kind(), "list" | "list_lit")) => {
                        let parts: Vec<String> = kids.iter().map(|x| clean(self.text(*x))).collect();
                        out.push(parts.join("/"));
                    }
                    _ => {
                        for x in kids.iter() {
                            self.lisp_module(*x, out, depth + 1);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// calls, imports, base types and type uses of a language that has only a `Spec`
    fn generic(&mut self, n: Node, nc: Option<usize>) {
        let Some(sp) = spec(self.lang) else { return };
        let k = n.kind();
        let line = n.start_position().row as u32 + 1;
        let lang = self.lang;
        if matches!(lang, Lang::Elisp | Lang::Racket | Lang::Scheme | Lang::Lisp) {
            self.lisp_pass(n, nc);
            if lang != Lang::Lisp {
                return;
            }
        }
        match lang {
            Lang::Zig if k == "builtin_function" => {
                if n.named_child(0).is_some_and(|b| self.text(b) == "@import")
                    && let Some(a) = n.child_by_field_name("arguments").or_else(|| n.named_child(1)).and_then(|a| a.named_child(0))
                {
                    self.out.imports.push((self.text(a).trim_matches('"').to_string(), line));
                }
            }
            Lang::Elixir if k == "call" => {
                let Some(t) = n.child_by_field_name("target") else { return };
                let name = self.text(t).to_string();
                let mut c0 = n.walk();
                let first = n.named_children(&mut c0).find(|x| x.kind() == "arguments").and_then(|a| a.named_child(0));
                match name.as_str() {
                    "alias" | "import" | "use" | "require" => {
                        if let Some(a) = first {
                            self.out.imports.push((self.text(a).to_string(), line));
                            // `use GenServer` pulls the module's behaviour in
                            if name == "use" && let Some(me) = nc {
                                self.out.refs.push(Ref { src: Some(me), name: self.text(a).to_string(), kind: "implements", line, method: false });
                            }
                        }
                    }
                    "defimpl" => {
                        if let (Some(a), Some(me)) = (first, nc) {
                            self.out.refs.push(Ref { src: Some(me), name: self.text(a).to_string(), kind: "implements", line, method: false });
                        }
                    }
                    // `@behaviour Foo` names a contract; `@doc`, `@spec` and the like are not calls
                    _ if n.parent().is_some_and(|p| p.kind() == "unary_operator" && self.text(p).starts_with('@')) => {
                        if name == "behaviour" && let (Some(a), Some(me)) = (first, nc) {
                            self.out.refs.push(Ref { src: Some(me), name: self.text(a).to_string(), kind: "implements", line, method: false });
                        }
                    }
                    "defmodule" | "defprotocol" | "def" | "defp" | "defmacro" | "defmacrop" | "defguard" | "defdelegate" | "defstruct" | "defexception" | "@" | "if" | "unless" | "case" | "cond" | "with" | "for" | "fn" | "quote" | "unquote" => {}
                    _ => {
                        // the head `greet(name)` of a `def greet(name) do` is a call node too: not a call
                        let in_def_head = n.parent().is_some_and(|p| p.kind() == "arguments" && p.parent().and_then(|g| g.child_by_field_name("target")).is_some_and(|t| matches!(self.text(t), "def" | "defp" | "defmacro" | "defmacrop" | "defguard" | "defdelegate")));
                        if in_def_head {
                            return;
                        }
                        if t.kind() == "dot" {
                            if let Some(m) = t.named_child(t.named_child_count().saturating_sub(1) as u32) {
                                self.out.refs.push(Ref { src: nc, name: self.text(m).to_string(), kind: "calls", line, method: true });
                            }
                        } else if t.kind() == "identifier" {
                            self.out.refs.push(Ref { src: nc, name, kind: "calls", line, method: false });
                        }
                    }
                }
            }
            Lang::Julia if matches!(k, "struct_definition" | "abstract_definition") => {
                if let (Some((_, Some(b))), Some(me)) = (self.julia_head(n), nc)
                    && b != "Any"
                {
                    self.out.refs.push(Ref { src: Some(me), name: b, kind: "extends", line, method: false });
                }
            }
            // `instance Shape P` implements Shape; `deriving (Show, Eq)` implements those classes
            Lang::Haskell if k == "instance" => {
                if let (Some(c), Some(me)) = (n.child_by_field_name("name").and_then(|x| self.tail(x, 0)), nc) {
                    self.out.refs.push(Ref { src: Some(me), name: c, kind: "implements", line, method: false });
                }
            }
            Lang::Haskell if k == "deriving" => {
                let mut stack = vec![n];
                while let Some(x) = stack.pop() {
                    let mut c = x.walk();
                    for ch in x.named_children(&mut c) {
                        if matches!(ch.kind(), "name" | "qualified_type") && ch.named_child_count() == 0 {
                            if let Some(me) = nc {
                                self.out.refs.push(Ref { src: Some(me), name: self.text(ch).to_string(), kind: "implements", line, method: false });
                            }
                        } else {
                            stack.push(ch);
                        }
                    }
                }
            }
            Lang::Dm if k == "subtype_definition" => {
                if let Some(me) = nc
                    && let Some(par) = self.out.syms[me].parent
                    && self.out.syms[par].kind == "class"
                {
                    let name = self.out.syms[par].name.clone();
                    self.out.refs.push(Ref { src: Some(me), name, kind: "extends", line, method: false });
                }
            }
            Lang::Erlang if k == "behaviour_attribute" => {
                let me = self.out.syms.iter().rposition(|s| s.kind == "mod");
                if let (Some(b), Some(me)) = (n.child_by_field_name("name"), me) {
                    self.out.refs.push(Ref { src: Some(me), name: self.text(b).to_string(), kind: "implements", line, method: false });
                }
            }
            Lang::Objc if k == "class_interface" => {
                if let (Some(b), Some(me)) = (n.child_by_field_name("superclass"), nc) {
                    self.out.refs.push(Ref { src: Some(me), name: self.text(b).to_string(), kind: "extends", line, method: false });
                }
                let mut c = n.walk();
                if let (Some(pa), Some(me)) = (n.named_children(&mut c).find(|x| x.kind() == "parameterized_arguments"), nc) {
                    let mut c2 = pa.walk();
                    for t in pa.named_children(&mut c2) {
                        if let Some(nm) = self.tail(t, 0) {
                            self.out.refs.push(Ref { src: Some(me), name: nm, kind: "implements", line, method: false });
                        }
                    }
                }
            }
            Lang::Powershell if k == "class_statement" => {
                let mut c = n.walk();
                let names: Vec<String> = n.named_children(&mut c).take_while(|x| x.kind() == "simple_name").skip(1).map(|x| self.text(x).to_string()).collect();
                if let Some(me) = nc {
                    for (i, b) in names.into_iter().enumerate() {
                        self.out.refs.push(Ref { src: Some(me), name: b, kind: if i == 0 { "extends" } else { "implements" }, line, method: false });
                    }
                }
            }
            Lang::Powershell if k == "command" => {
                let name = n.child_by_field_name("command_name").map(|x| self.text(x).to_string()).unwrap_or_default();
                let mut c = n.walk();
                let args: Vec<String> = n.child_by_field_name("command_elements").map(|e| e.named_children(&mut c).filter(|x| x.kind() == "generic_token").map(|x| self.text(x).to_string()).collect()).unwrap_or_default();
                let low = name.to_lowercase();
                if matches!(low.as_str(), "using" | "import-module" | "ipmo") {
                    if let Some(a) = args.iter().find(|a| !a.starts_with('-') && !matches!(a.to_lowercase().as_str(), "module" | "namespace" | "assembly" | "static")) {
                        self.out.imports.push((a.trim_matches(['"', '\'']).to_string(), line));
                    }
                    return;
                }
                // `. .\other.ps1` dot-sources a script
                if n.named_child(0).is_some_and(|x| x.kind() == "command_invokation_operator") && !name.is_empty() {
                    self.out.imports.push((name.trim_matches(['"', '\'']).to_string(), line));
                    return;
                }
            }
            Lang::Pascal if k == "declUses" => {
                let mut c = n.walk();
                for m in n.named_children(&mut c).filter(|x| x.kind() == "moduleName") {
                    self.out.imports.push((self.text(m).to_string(), line));
                }
            }
            Lang::Sv if k == "package_import_item" => {
                if let Some(a) = n.named_child(0) {
                    self.out.imports.push((self.text(a).to_string(), line));
                }
            }
            // `$ref`, tsconfig `extends`, a workflow step's `uses`: a pointer to another file or package
            Lang::Json | Lang::Yaml if matches!(k, "pair" | "block_mapping_pair") => {
                let key = n.child_by_field_name("key").map(|x| self.text(x).trim().trim_matches(['"', '\'']).to_string()).unwrap_or_default();
                if matches!(key.as_str(), "$ref" | "extends" | "uses" | "include" | "import") && let Some(v) = n.child_by_field_name("value") {
                    let mut targets = Vec::new();
                    if matches!(v.kind(), "string" | "flow_node") {
                        targets.push(v);
                    } else if v.kind() == "array" {
                        let mut c = v.walk();
                        targets.extend(v.named_children(&mut c).filter(|x| x.kind() == "string"));
                    }
                    for t in targets {
                        let w = self.text(t).trim().trim_matches(['"', '\'']).to_string();
                        if !w.is_empty() && w.len() < 200 && !w.contains('\n') {
                            self.out.imports.push((w, line));
                        }
                    }
                }
            }
            // the grammars call a receiver-less `f(x)` and `r.f(x)` both `call`; the name is in the `name` field
            Lang::Crystal | Lang::Nim if k == "call" => {
                if let Some(nm) = n.child_by_field_name("name") {
                    let method = n.named_child(0).is_some_and(|f| f.id() != nm.id());
                    if nm.kind() == "identifier" {
                        self.out.refs.push(Ref { src: nc, name: self.text(nm).to_string(), kind: "calls", line, method });
                    }
                }
            }
            // `use Foo::Bar qw(x)`, `use parent -norequire, 'Base'`, `require Other::Mod`, `our @ISA = ('Base')`
            Lang::Perl if k == "use_statement" => {
                let module = n.child_by_field_name("module").map(|m| self.text(m).to_string()).unwrap_or_default();
                if matches!(module.as_str(), "parent" | "base") {
                    let mut stack = vec![n];
                    while let Some(x) = stack.pop() {
                        let mut c = x.walk();
                        for ch in x.named_children(&mut c) {
                            match ch.kind() {
                                "string_content" => {
                                    let b = self.text(ch).to_string();
                                    self.out.imports.push((b.clone(), line));
                                    self.out.refs.push(Ref { src: nc, name: b, kind: "extends", line, method: false });
                                }
                                "quoted_word_list" => {
                                    for b in self.text(ch).trim_matches(['(', ')', '<', '>']).split_whitespace().map(str::to_string).collect::<Vec<_>>() {
                                        self.out.imports.push((b.clone(), line));
                                        self.out.refs.push(Ref { src: nc, name: b, kind: "extends", line, method: false });
                                    }
                                }
                                _ => stack.push(ch),
                            }
                        }
                    }
                } else if !module.is_empty() && !module.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                    // lower-case modules are pragmas (strict, warnings, utf8, lib)
                    self.out.imports.push((module, line));
                }
            }
            Lang::Perl if k == "require_expression" => {
                if let Some(m) = n.named_child(0).filter(|m| m.kind() == "bareword") {
                    self.out.imports.push((self.text(m).to_string(), line));
                }
            }
            Lang::Perl if k == "assignment_expression" && n.child_by_field_name("left").is_some_and(|l| self.text(l).contains("@ISA")) => {
                let mut stack = vec![n];
                while let Some(x) = stack.pop() {
                    let mut c = x.walk();
                    for ch in x.named_children(&mut c) {
                        if ch.kind() == "string_content" {
                            self.out.refs.push(Ref { src: nc, name: self.text(ch).to_string(), kind: "extends", line, method: false });
                        } else {
                            stack.push(ch);
                        }
                    }
                }
            }
            Lang::Hcl if k == "block" && n.named_child(0).is_some_and(|c| self.text(c) == "module") => {
                let mut c = n.walk();
                for b in n.named_children(&mut c).filter(|x| x.kind() == "body") {
                    let mut c2 = b.walk();
                    let srcs: Vec<String> = b
                        .named_children(&mut c2)
                        .filter(|x| x.kind() == "attribute" && x.named_child(0).is_some_and(|i| self.text(i) == "source"))
                        .filter_map(|a| a.named_child(1).map(|v| self.text(v).trim_matches('"').to_string()))
                        .collect();
                    for t in srcs {
                        self.out.imports.push((t, line));
                    }
                }
            }
            _ => {}
        }
        if sp.calls.contains(&k) {
            let skip = (lang == Lang::Dm && n.child_by_field_name("function").is_some_and(|f| f.kind() == "parent_proc")) || (lang == Lang::Haskell && n.child_by_field_name("function").is_none()) || lang == Lang::Julia && n.parent().is_some_and(|p| p.kind() == "signature" || (p.kind() == "assignment" && p.named_child(0).is_some_and(|c| c.id() == n.id())));
            let callee = ["function", "callee", "expr", "method"].iter().find_map(|f| n.child_by_field_name(f)).or_else(|| n.named_child(0));
            if let Some(c) = callee.filter(|_| !skip) {
                let ck = c.kind();
                let method = ["member", "navigation", "field", "select", "remote", "attribute", "dot"].iter().any(|m| ck.contains(m))
                    || n.parent().is_some_and(|p| p.kind() == "remote")
                    || (k == "message_expression" && n.child_by_field_name("receiver").is_some_and(|r| self.text(r) != "self"));
                if let Some(f) = self.tail(c, 0) {
                    // `obj.method` / `pkg::f` come back whole from the HDL grammars
                    let f = if matches!(lang, Lang::Sv | Lang::Verilog) { f.rsplit(['.', ':']).next().unwrap_or(&f).to_string() } else { f };
                    if lang == Lang::R && matches!(f.as_str(), "library" | "require" | "requireNamespace" | "source") {
                        if let Some(a) = n.child_by_field_name("arguments").and_then(|a| a.named_child(0)).and_then(|a| a.child_by_field_name("value")) {
                            self.out.imports.push((self.text(a).trim_matches(['"', '\'']).to_string(), line));
                        }
                    } else {
                        self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method });
                    }
                }
            }
        }
        if sp.imports.contains(&k) {
            let target = ["path", "source", "module", "file", "uri"].iter().find(|f| n.children_by_field_name(f, &mut n.walk()).count() == 1).and_then(|f| n.child_by_field_name(f));
            let raw = target.map(|t| self.text(t)).unwrap_or_else(|| self.text(n));
            let word = raw
                .split_whitespace()
                .map(|w| w.trim_matches(['"', '\'', ';', '<', '>', ',', '(', ')', '-', '@', '`']))
                .find(|w| !w.is_empty() && !matches!(*w, "import" | "Imports" | "using" | "open" | "include" | "include_lib" | "use" | "qualified" | "static" | "type" | "safe" | "module" | "with" | "uses" | "library" | "include"));
            if let Some(w) = word {
                self.out.imports.push((w.trim_end_matches(':').to_string(), line));
            }
        }
        if let (Some(&(_, rk)), Some(me)) = (sp.bases.iter().find(|b| b.0 == k), nc)
            && !(lang == Lang::Graphql && n.parent().is_some_and(|p| p.kind() == k))
            && !(lang == Lang::Sv && !n.parent().is_some_and(|p| p.kind() == "class_declaration"))
        {
            if matches!(lang, Lang::Pascal | Lang::Scala) {
                // `class(TBase, IThing)`, `extends B with G`: the first is the base class, the rest are interfaces or traits
                let mut c = n.walk();
                for (i, p) in n.children_by_field_name(if lang == Lang::Pascal { "parent" } else { "type" }, &mut c).filter(|p| p.is_named()).enumerate() {
                    if let Some(name) = self.tail(p, 0) {
                        if i > 0 && lang == Lang::Scala {
                            self.out.refs.push(Ref { src: Some(me), name: name.clone(), kind: "mixes_in", line, method: false });
                        }
                        self.out.refs.push(Ref { src: Some(me), name, kind: if i == 0 { rk } else { "implements" }, line, method: false });
                    }
                }
            } else {
                // F# bodies hold members too: only the first type after `inherit` / `interface` is the base
                let mut stack = if lang == Lang::Fsharp {
                    let mut c = n.walk();
                    n.named_children(&mut c).find(|x| x.kind() == "simple_type").into_iter().collect()
                } else {
                    vec![n]
                };
                while let Some(x) = stack.pop() {
                    let mut c = x.walk();
                    for ch in x.named_children(&mut c) {
                        let leaf = ch.named_child_count() == 0;
                        if ch.kind().ends_with("type_identifier") || (leaf && (ch.kind() == "identifier" || (ch.kind() == "name" && lang == Lang::Graphql) || (ch.kind() == "simple_identifier" && lang == Lang::Sv))) {
                            self.out.refs.push(Ref { src: Some(me), name: self.text(ch).to_string(), kind: rk, line, method: false });
                            if lang == Lang::Dart && k == "mixins" {
                                self.out.refs.push(Ref { src: Some(me), name: self.text(ch).to_string(), kind: "mixes_in", line, method: false });
                            }
                        } else {
                            stack.push(ch);
                        }
                    }
                }
            }
        }
        if sp.types.contains(&k)
            && let Some(name) = (if lang == Lang::Elm { n.named_child(0).and_then(|c| self.tail(c, 0)) } else { self.tail(n, 0) }).or_else(|| n.named_child(0).map(|c| self.text(c).to_string()))
        {
            let builtin = is_builtin(lang, &name);
            self.out.types.push(TypeUse { src: nc, name, role: "type", line, builtin });
        }
    }

    fn def_name(&self, n: Node, kind: &str) -> Option<String> {
        if self.lang == Lang::Rust && kind == "impl" {
            let t = n.child_by_field_name("type")?;
            let s = self.text(t);
            return Some(s.split('<').next().unwrap_or(s).trim().to_string());
        }
        if self.lang == Lang::Cpp && matches!(kind, "fn" | "method") {
            return self.cpp_decl(n).map(|x| x.0);
        }
        if self.lang == Lang::C && kind == "fn" {
            // declarator chain: function_declarator -> (pointer_declarator ->)* identifier
            let mut d = n.child_by_field_name("declarator")?;
            for _ in 0..8 {
                if d.kind() == "identifier" {
                    return Some(self.text(d).to_string());
                }
                d = d.child_by_field_name("declarator")?;
            }
            return None;
        }
        if spec(self.lang).is_some() {
            return self.spec_name(n, 0).filter(|x| !x.is_empty());
        }
        let nm = n.child_by_field_name("name")?;
        if self.lang == Lang::Lua {
            // `function M.greet` / `function M:greet` name the part after the dot
            return self.tail(nm, 0);
        }
        Some(self.text(nm).to_string())
    }

    fn visit(&mut self, n: Node, parent: Option<usize>, cur: Option<usize>, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let k = n.kind();
        let in_type = parent.map(|p| matches!(self.out.syms[p].kind, "impl" | "trait" | "class" | "interface" | "enum" | "struct")).unwrap_or(false);
        let mut my = None;
        // `procedure TBar.Create;` belongs to the class TBar, wherever the body sits in the unit
        let parent = if self.lang == Lang::Pascal && k == "defProc" { self.pascal_owner(n).or(parent) } else { parent };
        if let Some(kind) = self.def_kind(n, in_type)
            && let Some(name) = self.def_name(n, kind)
                && !name.is_empty() && name.len() < 200 {
                    let sig_end = n.child_by_field_name("body").map(|b| b.start_byte()).unwrap_or(n.end_byte());
                    let raw = std::str::from_utf8(&self.src[n.start_byte()..sig_end.max(n.start_byte())]).unwrap_or("");
                    self.out.syms.push(Sym {
                        kind,
                        name,
                        line: n.start_position().row as u32 + 1,
                        end: n.end_position().row as u32 + 1,
                        sig: clip(raw, 200),
                        parent,
                        doc: self.doc_of(n),
                    });
                    my = Some(self.out.syms.len() - 1);
                    self.heritage(n, kind, my.unwrap());
                }
        let (np, nc) = match my {
            Some(i) => (Some(i), Some(i)),
            None => (parent, cur),
        };
        self.members(n, nc);
        if k.contains("comment") && !n.parent().is_some_and(|p| p.kind().contains("comment")) {
            self.note(n, np);
        }
        match (self.lang, k) {
            (Lang::Rust, "call_expression")
            | (Lang::Python, "call")
            | (Lang::Js | Lang::Ts | Lang::Tsx, "call_expression")
            | (Lang::Go, "call_expression")
            | (Lang::C | Lang::Cpp, "call_expression") => {
                let callee = n.child_by_field_name("function");
                let method = callee.is_some_and(|c| matches!(c.kind(), "field_expression" | "member_expression" | "attribute" | "selector_expression"));
                let line = n.start_position().row as u32 + 1;
                if let Some(f) = callee.and_then(|f| self.tail(f, 0)) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method });
                }
                let args = n.child_by_field_name("arguments");
                // `require('x')` and `import('x')` load a module like an import statement
                if matches!(self.lang, Lang::Js | Lang::Ts | Lang::Tsx)
                    && callee.is_some_and(|c| c.kind() == "import" || (c.kind() == "identifier" && self.text(c) == "require"))
                    && let Some(a) = args.and_then(|a| a.named_child(0)).filter(|a| matches!(a.kind(), "string" | "template_string"))
                {
                    self.out.imports.push((self.text(a).trim_matches(['"', '\'', '`']).to_string(), line));
                }
                // `importlib.import_module("pkg.mod")` and `__import__("pkg.mod")` load a module by name
                if self.lang == Lang::Python
                    && callee.is_some_and(|c| matches!(self.text(c), "importlib.import_module" | "import_module" | "__import__"))
                    && let Some(a) = args.and_then(|a| a.named_child(0)).filter(|a| a.kind() == "string")
                {
                    self.out.imports.push((self.text(a).trim_matches(['"', '\'']).to_string(), line));
                }
                if matches!(self.lang, Lang::Rust | Lang::Python | Lang::Js | Lang::Ts | Lang::Tsx | Lang::Go)
                    && let Some(a) = args
                {
                    let mut c = a.walk();
                    for x in a.named_children(&mut c).filter(|x| x.kind() == "identifier") {
                        self.cand.push((nc, self.text(x).to_string(), line));
                    }
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx | Lang::Python, "pair") => {
                if let Some(v) = n.child_by_field_name("value").filter(|v| v.kind() == "identifier") {
                    self.cand.push((nc, self.text(v).to_string(), n.start_position().row as u32 + 1));
                }
            }
            // `export * from './x'`, `export { a } from './x'`
            (Lang::Js | Lang::Ts | Lang::Tsx, "export_statement") => {
                if let Some(s) = n.child_by_field_name("source") {
                    self.out.imports.push((self.text(s).trim_matches(['"', '\'', '`']).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "new_expression") => {
                if let Some(f) = n.child_by_field_name("constructor").and_then(|f| self.tail(f, 0)) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method: false });
                }
            }
            (Lang::Cs, "invocation_expression") => {
                let callee = n.child_by_field_name("function");
                let method = callee.is_some_and(|c| c.kind() == "member_access_expression" && c.child_by_field_name("expression").is_some_and(|e| e.kind() != "this_expression"));
                if let Some(f) = callee.and_then(|f| self.tail(f, 0)) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method });
                }
            }
            (Lang::Cs, "object_creation_expression") | (Lang::Php, "object_creation_expression") => {
                let t = n.child_by_field_name("type").or_else(|| n.named_child(0));
                if let Some(f) = t.and_then(|f| self.tail(f, 0)) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method: false });
                }
            }
            (Lang::Cs, "using_directive") => {
                if let Some(a) = n.named_child(0).filter(|a| matches!(a.kind(), "identifier" | "qualified_name")) {
                    self.out.imports.push((self.text(a).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Ruby, "call") => {
                let line = n.start_position().row as u32 + 1;
                let recv = n.child_by_field_name("receiver");
                if let Some(m) = n.child_by_field_name("method").map(|x| self.text(x).to_string()) {
                    let arg = n.child_by_field_name("arguments").and_then(|a| a.named_child(0));
                    match (recv.is_none(), m.as_str()) {
                        (true, "require" | "require_relative" | "load") => {
                            if let Some(s) = arg.filter(|s| s.kind() == "string") {
                                let t = self.text(s).trim_matches(['"', '\'']).to_string();
                                let t = if m == "require_relative" && !t.starts_with('.') { format!("./{t}") } else { t };
                                self.out.imports.push((t, line));
                            }
                        }
                        (true, "include" | "extend" | "prepend") => {
                            if let (Some(a), Some(me)) = (arg.and_then(|a| self.tail(a, 0)), nc) {
                                self.out.refs.push(Ref { src: Some(me), name: a, kind: "implements", line, method: false });
                            }
                        }
                        (true, "attr_accessor" | "attr_reader" | "attr_writer") => {
                            let mut c = n.walk();
                            let names: Vec<String> = n.child_by_field_name("arguments").map(|a| a.named_children(&mut c).map(|s| self.text(s).trim_start_matches(':').to_string()).collect()).unwrap_or_default();
                            for name in names {
                                self.member(nc, "field", name, None, "field", line);
                            }
                        }
                        _ => self.out.refs.push(Ref { src: nc, name: m, kind: "calls", line, method: recv.is_some_and(|r| r.kind() != "self") }),
                    }
                }
            }
            (Lang::Php, "function_call_expression" | "member_call_expression" | "scoped_call_expression" | "nullsafe_member_call_expression") => {
                let line = n.start_position().row as u32 + 1;
                let (name, method) = match n.kind() {
                    "function_call_expression" => (n.child_by_field_name("function").and_then(|f| self.tail(f, 0)), false),
                    "scoped_call_expression" => (n.child_by_field_name("name").map(|x| self.text(x).to_string()), false),
                    _ => (n.child_by_field_name("name").map(|x| self.text(x).to_string()), n.child_by_field_name("object").is_some_and(|o| self.text(o) != "$this")),
                };
                if let Some(f) = name {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method });
                }
            }
            (Lang::Php, "namespace_use_clause") => {
                if let Some(q) = n.named_child(0) {
                    self.out.imports.push((self.text(q).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Php, "require_expression" | "require_once_expression" | "include_expression" | "include_once_expression") => {
                if let Some(s) = n.named_child(0).filter(|s| s.kind() == "string") {
                    self.out.imports.push((self.text(s).trim_matches(['"', '\'']).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Kotlin, "call_expression") => {
                let line = n.start_position().row as u32 + 1;
                if let Some(c) = n.named_child(0) {
                    let method = c.kind() == "navigation_expression";
                    let name = if method { c.named_child(c.named_child_count().saturating_sub(1) as u32).map(|x| self.text(x).to_string()) } else { self.tail(c, 0) };
                    if let Some(f) = name {
                        self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method });
                    }
                }
            }
            (Lang::Kotlin, "import") => {
                if let Some(q) = n.named_child(0) {
                    self.out.imports.push((self.text(q).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Lua, "function_call") => {
                let line = n.start_position().row as u32 + 1;
                if let Some(callee) = n.child_by_field_name("name") {
                    let method = callee.kind() != "identifier";
                    let name = self.tail(callee, 0);
                    if name.as_deref() == Some("require") && !method {
                        if let Some(s) = n.child_by_field_name("arguments").and_then(|a| a.named_child(0)).filter(|s| s.kind() == "string") {
                            self.out.imports.push((self.text(s).trim_matches(['"', '\'']).to_string(), line));
                        }
                    } else if let Some(f) = name {
                        self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method });
                    }
                }
            }
            (Lang::Java, "method_invocation") => {
                if let Some(f) = n.child_by_field_name("name").map(|x| self.text(x).to_string()) {
                    let method = n.child_by_field_name("object").is_some();
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method });
                }
            }
            (Lang::Java, "object_creation_expression") | (Lang::Cpp, "new_expression") => {
                if let Some(f) = n.child_by_field_name("type").and_then(|f| self.tail(f, 0)) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method: false });
                }
            }
            (Lang::Bash, "command") => {
                if let Some(nm) = n.child_by_field_name("name").map(|x| self.text(x).to_string()) {
                    let line = n.start_position().row as u32 + 1;
                    if matches!(nm.as_str(), "source" | ".") {
                        if let Some(a) = n.child_by_field_name("argument") {
                            self.out.imports.push((self.text(a).trim_matches(['"', '\'']).to_string(), line));
                        }
                    } else if !nm.starts_with(['$', '-']) && !nm.contains(['"', '\'', '=']) {
                        self.out.refs.push(Ref { src: nc, name: nm, kind: "calls", line, method: false });
                    }
                }
            }
            (Lang::Gd, "call") => {
                if let Some(f) = n.named_child(0).filter(|x| x.kind() == "identifier").map(|x| self.text(x).to_string()) {
                    let line = n.start_position().row as u32 + 1;
                    if (f == "preload" || f == "load")
                        && let Some(s) = n.child_by_field_name("arguments").and_then(|a| a.named_child(0)).filter(|s| s.kind() == "string") {
                            self.out.imports.push((self.text(s).trim_matches('"').trim_start_matches("res://").to_string(), line));
                        }
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line, method: false });
                }
            }
            (Lang::Gd, "attribute_call") => {
                if let Some(f) = n.named_child(0).filter(|x| x.kind() == "identifier").map(|x| self.text(x).to_string()) {
                    self.out.refs.push(Ref { src: nc, name: f, kind: "calls", line: n.start_position().row as u32 + 1, method: true });
                }
            }
            (Lang::Java, "import_declaration") => {
                if let Some(a) = n.named_child(0) {
                    self.out.imports.push((self.text(a).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Rust, "macro_invocation") => {
                if let Some(f) = n.child_by_field_name("macro").and_then(|f| self.tail(f, 0)) {
                    // the trailing ! keeps `format!` from resolving to a function named format
                    self.out.refs.push(Ref { src: nc, name: format!("{f}!"), kind: "calls", line: n.start_position().row as u32 + 1, method: false });
                }
            }
            (Lang::Rust, "mod_item") if n.child_by_field_name("body").is_none() => {
                if let Some(nm) = n.child_by_field_name("name") {
                    self.out.imports.push((format!("mod:{}", self.text(nm)), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Rust, "use_declaration") => {
                if let Some(a) = n.child_by_field_name("argument") {
                    self.out.imports.push((self.text(a).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Python, "import_statement") => {
                let mut c = n.walk();
                for ch in n.children_by_field_name("name", &mut c) {
                    let t = if ch.kind() == "aliased_import" { ch.child_by_field_name("name").unwrap_or(ch) } else { ch };
                    self.out.imports.push((self.text(t).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Python, "import_from_statement") => {
                if let Some(m) = n.child_by_field_name("module_name") {
                    self.out.imports.push((self.text(m).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "import_statement") => {
                if let Some(s) = n.child_by_field_name("source") {
                    self.out.imports.push((self.text(s).trim_matches(['"', '\'', '`']).to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::Go, "import_spec") => {
                if let Some(s) = n.child_by_field_name("path") {
                    self.out.imports.push((self.text(s).trim_matches('"').to_string(), n.start_position().row as u32 + 1));
                }
            }
            (Lang::C | Lang::Cpp, "preproc_include") => {
                if let Some(s) = n.child_by_field_name("path") {
                    self.out.imports.push((self.text(s).trim_matches(['"', '<', '>']).to_string(), n.start_position().row as u32 + 1));
                }
            }
            _ => self.generic(n, nc),
        }
        let mut c = n.walk();
        for ch in n.children(&mut c) {
            self.visit(ch, np, nc, depth + 1);
        }
    }

    /// Rationale comments (`NOTE:`, `WHY:`, `HACK:` ...) and ADR / RFC citations become `note` and `cite`
    /// symbols under the symbol they sit in, so the reason behind code can be found like code.
    fn note(&mut self, n: Node, parent: Option<usize>) {
        let t = self.text(n).to_string();
        if t.len() > 4000 {
            return;
        }
        note_text(self.out, &t, n.start_position().row as u32 + 1, parent);
    }

    /// first line of the comment block right above `n` (or of the docstring inside it, for Python)
    fn doc_of(&self, n: Node) -> String {
        if self.lang == Lang::Python {
            let Some(b) = n.child_by_field_name("body") else { return String::new() };
            let Some(first) = b.named_child(0) else { return String::new() };
            let Some(s) = (first.kind() == "expression_statement").then(|| first.named_child(0)).flatten().filter(|s| s.kind() == "string") else { return String::new() };
            let t = self.text(s).trim_start_matches(|c: char| c.is_ascii_alphabetic()).trim_matches(['"', '\'']);
            return clip(t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(""), 160);
        }
        let mut anchor = n;
        if let Some(p) = n.parent()
            && p.kind() == "export_statement" {
                anchor = p;
            }
        let mut block: Vec<&str> = Vec::new();
        let mut row = anchor.start_position().row;
        let mut cur = anchor.prev_sibling();
        while let Some(c) = cur {
            let ck = c.kind();
            if matches!(ck, "attribute_item" | "inner_attribute_item" | "decorator") {
                row = c.start_position().row;
                cur = c.prev_sibling();
                continue;
            }
            if !ck.contains("comment") {
                break;
            }
            let e = c.end_position();
            let last = if e.column == 0 && e.row > c.start_position().row { e.row - 1 } else { e.row };
            if last + 1 < row {
                break;
            }
            block.push(self.text(c));
            row = c.start_position().row;
            cur = c.prev_sibling();
        }
        block.reverse();
        for t in block {
            for l in t.lines() {
                let mut l = l.trim().trim_start_matches(['/', '*', '!', '#']).trim_end_matches(['*', '/']).trim();
                if self.lang == Lang::Lua {
                    l = l.trim_start_matches('-').trim();
                }
                if !l.is_empty() {
                    return clip(l, 160);
                }
            }
        }
        String::new()
    }

    /// every type named inside a type expression; built-ins are flagged, not dropped
    fn types_in(&mut self, n: Node, src: Option<usize>, role: &'static str) {
        let line = n.start_position().row as u32 + 1;
        let mut stack = vec![n];
        let mut seen = 0;
        while let Some(x) = stack.pop() {
            seen += 1;
            if seen > 200 {
                break;
            }
            let found: Option<(String, bool)> = match x.kind() {
                "primitive_type" | "predefined_type" | "sized_type_specifier" | "integral_type" | "floating_point_type" | "boolean_type" | "void_type" => Some((clip(self.text(x), 40), true)),
                "type_identifier" => {
                    let t = self.text(x).to_string();
                    let b = is_builtin(self.lang, &t);
                    Some((t, b))
                }
                "identifier" if matches!(self.lang, Lang::Python | Lang::Gd | Lang::Cs | Lang::Kotlin) => {
                    let t = self.text(x).to_string();
                    let b = is_builtin(self.lang, &t);
                    Some((t, b))
                }
                "name" if self.lang == Lang::Php => {
                    let t = self.text(x).to_string();
                    let b = is_builtin(self.lang, &t);
                    Some((t, b))
                }
                "string" if self.lang == Lang::Python => {
                    // forward reference: x: "User"
                    let t = self.text(x).trim_matches(['"', '\'']).to_string();
                    if !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || c == '_') {
                        let b = is_builtin(self.lang, &t);
                        self.out.types.push(TypeUse { src, name: t, role, line, builtin: b });
                    }
                    continue;
                }
                "attribute" if self.lang == Lang::Python => {
                    if let Some(t) = self.tail(x, 0) {
                        let b = is_builtin(self.lang, &t);
                        self.out.types.push(TypeUse { src, name: t, role, line, builtin: b });
                    }
                    continue;
                }
                _ => None,
            };
            if let Some((name, builtin)) = found {
                self.out.types.push(TypeUse { src, name, role, line, builtin });
            }
            let mut c = x.walk();
            for ch in x.children(&mut c) {
                stack.push(ch);
            }
        }
    }

    fn member(&mut self, owner: Option<usize>, kind: &'static str, name: String, ty: Option<Node>, role: &'static str, line: u32) {
        if name.is_empty() {
            return;
        }
        let tys = ty.map(|t| clip(self.text(t).trim_start_matches(':').trim(), 60)).unwrap_or_default();
        if let Some(o) = owner {
            self.out.members.push(Member { owner: o, kind, name: clip(&name, 80), ty: tys, line });
        }
        if let Some(t) = ty {
            self.types_in(t, owner, role);
        }
    }

    fn decl_name(&self, mut d: Node) -> String {
        for _ in 0..8 {
            if matches!(d.kind(), "identifier" | "field_identifier" | "type_identifier") {
                return self.text(d).to_string();
            }
            match d.child_by_field_name("declarator").or_else(|| d.kind().ends_with("declarator").then(|| d.named_child(0)).flatten()) {
                Some(x) => d = x,
                None => return String::new(),
            }
        }
        String::new()
    }

    /// fields, variants, parameters and return types of the symbol `cur`, with the types they name
    fn members(&mut self, n: Node, cur: Option<usize>) {
        let line = n.start_position().row as u32 + 1;
        let nm = |w: &Walk, f: &str| n.child_by_field_name(f).map(|x| w.text(x).to_string()).unwrap_or_default();
        match (self.lang, n.kind()) {
            (Lang::Rust, "field_declaration") => {
                let name = nm(self, "name");
                self.member(cur, "field", name, n.child_by_field_name("type"), "field", line);
            }
            (Lang::Rust, "ordered_field_declaration_list") => {
                let mut c = n.walk();
                let tys: Vec<Node> = n.children_by_field_name("type", &mut c).collect();
                for (i, t) in tys.into_iter().enumerate() {
                    self.member(cur, "field", i.to_string(), Some(t), "field", line);
                }
            }
            (Lang::Rust, "enum_variant") => {
                let name = nm(self, "name");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Rust, "parameter") if n.parent().is_some_and(|p| p.kind() == "parameters") => {
                let name = nm(self, "pattern");
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Rust, "function_item" | "function_signature_item") => {
                if let Some(r) = n.child_by_field_name("return_type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Rust, "type_item" | "const_item" | "static_item") => {
                if let Some(t) = n.child_by_field_name("type") {
                    self.types_in(t, cur, "type");
                }
            }
            (Lang::Java, "field_declaration") => {
                let mut c = n.walk();
                let names: Vec<String> = n.children_by_field_name("declarator", &mut c).filter_map(|d| d.child_by_field_name("name")).map(|x| self.text(x).to_string()).collect();
                let ty = n.child_by_field_name("type");
                for (i, name) in names.into_iter().enumerate() {
                    if i == 0 {
                        self.member(cur, "field", name, ty, "field", line);
                    } else if let Some(o) = cur {
                        let t = ty.map(|t| clip(self.text(t), 60)).unwrap_or_default();
                        self.out.members.push(Member { owner: o, kind: "field", name, ty: t, line });
                    }
                }
            }
            (Lang::Java, "formal_parameter" | "spread_parameter") => {
                let name = nm(self, "name");
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Java, "method_declaration") => {
                if let Some(r) = n.child_by_field_name("type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Java, "enum_constant") => {
                let name = nm(self, "name");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Cs, "field_declaration") => {
                let mut c = n.walk();
                let Some(vd) = n.children(&mut c).find(|x| x.kind() == "variable_declaration") else { return };
                let ty = vd.child_by_field_name("type");
                let mut c2 = vd.walk();
                let names: Vec<String> = vd.named_children(&mut c2).filter(|x| x.kind() == "variable_declarator").filter_map(|d| d.child_by_field_name("name").or_else(|| d.named_child(0))).map(|x| self.text(x).to_string()).collect();
                for (i, name) in names.into_iter().enumerate() {
                    if i == 0 {
                        self.member(cur, "field", name, ty, "field", line);
                    } else if let Some(o) = cur {
                        let t = ty.map(|t| clip(self.text(t), 60)).unwrap_or_default();
                        self.out.members.push(Member { owner: o, kind: "field", name, ty: t, line });
                    }
                }
            }
            (Lang::Cs, "property_declaration") => {
                let name = nm(self, "name");
                self.member(cur, "field", name, n.child_by_field_name("type"), "field", line);
            }
            (Lang::Cs, "parameter") => {
                let name = nm(self, "name");
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Cs, "method_declaration") => {
                if let Some(r) = n.child_by_field_name("returns") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Cs, "enum_member_declaration") | (Lang::Php, "enum_case") => {
                let name = nm(self, "name");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Ruby, "method_parameters") => {
                let mut c = n.walk();
                let names: Vec<String> = n.named_children(&mut c).filter_map(|p| if p.kind() == "identifier" { Some(self.text(p).to_string()) } else { p.child_by_field_name("name").map(|x| self.text(x).to_string()) }).collect();
                for name in names {
                    self.member(cur, "param", name, None, "param", line);
                }
            }
            (Lang::Php, "property_declaration") => {
                let ty = n.child_by_field_name("type");
                let mut c = n.walk();
                let names: Vec<String> = n.named_children(&mut c).filter(|x| x.kind() == "property_element").filter_map(|e| e.child_by_field_name("name")).map(|x| self.text(x).trim_start_matches('$').to_string()).collect();
                for (i, name) in names.into_iter().enumerate() {
                    if i == 0 {
                        self.member(cur, "field", name, ty, "field", line);
                    } else if let Some(o) = cur {
                        self.out.members.push(Member { owner: o, kind: "field", name, ty: ty.map(|t| clip(self.text(t), 60)).unwrap_or_default(), line });
                    }
                }
            }
            (Lang::Php, "const_element") => {
                let name = n.named_child(0).map(|x| self.text(x).to_string()).unwrap_or_default();
                self.member(cur, "field", name, None, "field", line);
            }
            (Lang::Php, "simple_parameter" | "property_promotion_parameter" | "variadic_parameter") => {
                let name = nm(self, "name").trim_start_matches('$').to_string();
                self.member(cur, if n.kind() == "property_promotion_parameter" { "field" } else { "param" }, name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Php, "method_declaration" | "function_definition") => {
                if let Some(r) = n.child_by_field_name("return_type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Kotlin, "class_parameter") => {
                let mut c = n.walk();
                let is_field = n.children(&mut c).any(|x| matches!(x.kind(), "val" | "var"));
                let mut c2 = n.walk();
                let kids: Vec<Node> = n.named_children(&mut c2).filter(|x| x.kind() != "modifiers").collect();
                let name = kids.first().map(|x| self.text(*x).to_string()).unwrap_or_default();
                let ty = kids.get(1).copied();
                self.member(cur, if is_field { "field" } else { "param" }, name, ty, if is_field { "field" } else { "param" }, line);
            }
            (Lang::Kotlin, "parameter") => {
                let mut c = n.walk();
                let kids: Vec<Node> = n.named_children(&mut c).collect();
                let name = kids.first().map(|x| self.text(*x).to_string()).unwrap_or_default();
                self.member(cur, "param", name, kids.get(1).copied(), "param", line);
            }
            (Lang::Kotlin, "property_declaration") if n.parent().is_some_and(|p| matches!(p.kind(), "class_body" | "source_file")) => {
                let mut c = n.walk();
                if let Some(vd) = n.named_children(&mut c).find(|x| x.kind() == "variable_declaration") {
                    let name = vd.named_child(0).map(|x| self.text(x).to_string()).unwrap_or_default();
                    self.member(cur, "field", name, vd.named_child(1), "field", line);
                }
            }
            (Lang::Kotlin, "function_declaration") => {
                let mut c = n.walk();
                let mut after_params = false;
                let mut ret = None;
                for ch in n.named_children(&mut c) {
                    if ch.kind() == "function_value_parameters" {
                        after_params = true;
                    } else if after_params && matches!(ch.kind(), "user_type" | "nullable_type") {
                        ret = Some(ch);
                        break;
                    }
                }
                if let Some(r) = ret {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Kotlin, "enum_entry") => {
                let name = n.named_child(0).map(|x| self.text(x).to_string()).unwrap_or_default();
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Lua, "parameters") if n.parent().is_some_and(|p| p.kind() == "function_declaration") => {
                let mut c = n.walk();
                let names: Vec<String> = n.named_children(&mut c).filter(|x| x.kind() == "identifier").map(|x| self.text(x).to_string()).collect();
                for name in names {
                    self.member(cur, "param", name, None, "param", line);
                }
            }
            (Lang::Gd, "enumerator") => {
                let name = nm(self, "left");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Gd, "variable_statement" | "const_statement") if n.parent().is_some_and(|p| matches!(p.kind(), "source" | "class_body")) => {
                let name = nm(self, "name");
                self.member(cur, "field", name, n.child_by_field_name("type"), "field", line);
            }
            (Lang::Gd, "function_definition") => {
                if let Some(r) = n.child_by_field_name("return_type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Python | Lang::Gd, "typed_parameter") => {
                let name = n.named_child(0).filter(|x| x.kind() == "identifier").map(|x| self.text(x).to_string()).unwrap_or_default();
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Python | Lang::Gd, "typed_default_parameter") => {
                let name = nm(self, "name");
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Python, "function_definition") => {
                if let Some(r) = n.child_by_field_name("return_type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Python, "assignment") if cur.is_some_and(|c| self.out.syms[c].kind == "class") => {
                if let Some(t) = n.child_by_field_name("type") {
                    let name = nm(self, "left");
                    self.member(cur, "field", name, Some(t), "field", line);
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "required_parameter" | "optional_parameter") => {
                let name = nm(self, "pattern");
                self.member(cur, "param", name, n.child_by_field_name("type"), "param", line);
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "public_field_definition" | "property_signature" | "field_definition") => {
                let name = nm(self, "name");
                self.member(cur, "field", name, n.child_by_field_name("type"), "field", line);
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "function_declaration" | "method_definition" | "method_signature" | "arrow_function" | "function_expression" | "function_signature" | "abstract_method_signature") => {
                if let Some(r) = n.child_by_field_name("return_type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "enum_assignment") => {
                let name = nm(self, "name");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "property_identifier") if n.parent().is_some_and(|p| p.kind() == "enum_body") => {
                let name = self.text(n).to_string();
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::Go, "parameter_declaration" | "field_declaration") => {
                let in_result = n.parent().is_some_and(|l| l.parent().and_then(|f| f.child_by_field_name("result")).is_some_and(|r| r.id() == l.id()));
                let kind = if n.kind() == "field_declaration" { "field" } else if in_result { "ret" } else { "param" };
                let mut c = n.walk();
                let names: Vec<String> = n.children_by_field_name("name", &mut c).map(|x| self.text(x).to_string()).collect();
                let ty = n.child_by_field_name("type");
                let names = if names.is_empty() { vec!["_".to_string()] } else { names };
                for (i, name) in names.into_iter().enumerate() {
                    if i == 0 {
                        self.member(cur, kind, name, ty, kind, line);
                    } else if let Some(o) = cur {
                        let t = ty.map(|t| clip(self.text(t), 60)).unwrap_or_default();
                        self.out.members.push(Member { owner: o, kind, name, ty: t, line });
                    }
                }
            }
            (Lang::Go, "function_declaration" | "method_declaration") => {
                // a single unnamed result is a bare type; a list is covered by its parameter_declarations
                if let Some(r) = n.child_by_field_name("result").filter(|r| r.kind() != "parameter_list") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            (Lang::C | Lang::Cpp, "parameter_declaration" | "field_declaration")
                if !(cur.is_some_and(|c| matches!(self.out.syms[c].kind, "class" | "struct"))
                    && (n.kind() == "parameter_declaration" || has_kind(n, "function_declarator"))) =>
            {
                let kind = if n.kind() == "field_declaration" { "field" } else { "param" };
                let name = n.child_by_field_name("declarator").map(|d| self.decl_name(d)).unwrap_or_default();
                self.member(cur, kind, name, n.child_by_field_name("type"), kind, line);
            }
            (Lang::C | Lang::Cpp, "enumerator") => {
                let name = nm(self, "name");
                self.member(cur, "variant", name, None, "field", line);
            }
            (Lang::C | Lang::Cpp, "function_definition") => {
                if let Some(r) = n.child_by_field_name("type") {
                    self.member(cur, "ret", "->".into(), Some(r), "ret", line);
                }
            }
            _ => {}
        }
    }

    /// `impl Trait for Type`, `class A(B)`, `class A extends B implements C`
    fn heritage(&mut self, n: Node, kind: &str, me: usize) {
        let line = n.start_position().row as u32 + 1;
        let add = |name: String, k: &'static str, w: &mut Walk| {
            if !name.is_empty() {
                w.out.refs.push(Ref { src: Some(me), name, kind: k, line, method: false });
            }
        };
        match (self.lang, kind) {
            (Lang::Rust, "impl") => {
                if let Some(t) = n.child_by_field_name("trait")
                    && let Some(s) = self.tail(t, 0).or_else(|| t.child_by_field_name("type").and_then(|x| self.tail(x, 0))) {
                        add(s, "implements", self);
                    }
            }
            (Lang::Java, "class") => {
                if let Some(s) = n.child_by_field_name("superclass").and_then(|s| s.named_child(0)).and_then(|t| self.tail(t, 0)) {
                    add(s, "extends", self);
                }
                if let Some(l) = n.child_by_field_name("interfaces") {
                    let mut c = l.walk();
                    let names: Vec<String> = l.named_children(&mut c).flat_map(|tl| { let mut c2 = tl.walk(); tl.named_children(&mut c2).collect::<Vec<_>>() }).filter_map(|t| self.tail(t, 0)).collect();
                    for s in names {
                        add(s, "implements", self);
                    }
                }
            }
            // an embedded type (`struct { Base }`, `interface { Reader }`) brings its methods in: an extends edge
            (Lang::Go, "struct" | "interface") => {
                let mut names: Vec<String> = Vec::new();
                if let Some(t) = n.child_by_field_name("type") {
                    let mut c = t.walk();
                    for ch in t.named_children(&mut c) {
                        let mut c2 = ch.walk();
                        match ch.kind() {
                            "field_declaration_list" => {
                                for f in ch.named_children(&mut c2).filter(|f| f.kind() == "field_declaration" && f.child_by_field_name("name").is_none()) {
                                    if let Some(ty) = f.child_by_field_name("type") {
                                        names.push(self.text(ty).trim_start_matches('*').rsplit('.').next().unwrap_or("").to_string());
                                    }
                                }
                            }
                            "type_elem" => {
                                if let Some(ty) = ch.named_child(0).filter(|_| ch.named_child_count() == 1) {
                                    names.push(self.text(ty).rsplit('.').next().unwrap_or("").to_string());
                                }
                            }
                            _ => {}
                        }
                    }
                }
                for s in names.into_iter().filter(|s| s.chars().all(|c| c.is_alphanumeric() || c == '_')) {
                    add(s, "extends", self);
                }
            }
            (Lang::Java, "interface") => {
                let mut c = n.walk();
                let mut names = Vec::new();
                for ch in n.children(&mut c) {
                    if ch.kind() == "extends_interfaces" {
                        let mut c2 = ch.walk();
                        for tl in ch.named_children(&mut c2) {
                            let mut c3 = tl.walk();
                            names.extend(tl.named_children(&mut c3).filter_map(|t| self.tail(t, 0)));
                        }
                    }
                }
                for s in names {
                    add(s, "extends", self);
                }
            }
            (Lang::Cs, "class" | "struct" | "interface") => {
                let mut c = n.walk();
                let mut names = Vec::new();
                for ch in n.children(&mut c) {
                    if ch.kind() == "base_list" {
                        let mut c2 = ch.walk();
                        names.extend(ch.named_children(&mut c2).filter_map(|t| self.tail(t, 0)));
                    }
                }
                for (i, s) in names.into_iter().enumerate() {
                    // C# writes the base class first and the interfaces after it, all in one list; the I-prefix tells them apart
                    let iface = s.len() > 1 && s.starts_with('I') && s[1..].starts_with(|c: char| c.is_ascii_uppercase());
                    add(s, if kind == "interface" { "extends" } else if iface || i > 0 { "implements" } else { "extends" }, self);
                }
            }
            (Lang::Ruby, "class") => {
                if let Some(s) = n.child_by_field_name("superclass").and_then(|s| s.named_child(0)).and_then(|t| self.tail(t, 0)) {
                    add(s, "extends", self);
                }
            }
            (Lang::Php, "class" | "interface" | "trait") => {
                let mut c = n.walk();
                let mut found: Vec<(String, &'static str)> = Vec::new();
                for ch in n.children(&mut c) {
                    let k = match ch.kind() {
                        "base_clause" => "extends",
                        "class_interface_clause" => "implements",
                        _ => continue,
                    };
                    let mut c2 = ch.walk();
                    found.extend(ch.named_children(&mut c2).filter_map(|t| self.tail(t, 0)).map(|s| (s, k)));
                }
                if let Some(b) = n.child_by_field_name("body") {
                    let mut c3 = b.walk();
                    for u in b.named_children(&mut c3).filter(|x| x.kind() == "use_declaration") {
                        let mut c4 = u.walk();
                        found.extend(u.named_children(&mut c4).filter_map(|t| self.tail(t, 0)).map(|s| (s, "mixes_in")));
                    }
                }
                for (s, k) in found {
                    if k == "mixes_in" {
                        add(s.clone(), "implements", self);
                    }
                    add(s, k, self);
                }
            }
            (Lang::Kotlin, "class" | "interface" | "enum") => {
                let mut c = n.walk();
                let mut found: Vec<(String, &'static str)> = Vec::new();
                for ch in n.children(&mut c) {
                    if ch.kind() != "delegation_specifiers" {
                        continue;
                    }
                    let mut c2 = ch.walk();
                    for d in ch.named_children(&mut c2) {
                        let Some(t) = d.named_child(0) else { continue };
                        let call = t.kind() == "constructor_invocation";
                        if let Some(s) = self.tail(if call { t.named_child(0).unwrap_or(t) } else { t }, 0) {
                            found.push((s, if call { "extends" } else { "implements" }));
                        }
                    }
                }
                for (s, k) in found {
                    add(s, k, self);
                }
            }
            (Lang::Cpp, "class" | "struct") => {
                let mut c = n.walk();
                let mut names = Vec::new();
                for ch in n.children(&mut c) {
                    if ch.kind() == "base_class_clause" {
                        let mut c2 = ch.walk();
                        names.extend(ch.named_children(&mut c2).filter(|x| x.kind() != "access_specifier").filter_map(|t| self.tail(t, 0)));
                    }
                }
                for s in names {
                    add(s, "extends", self);
                }
            }
            (Lang::Gd, "class") => {
                if let Some(s) = n.child_by_field_name("extends").and_then(|e| e.named_child(0)).filter(|t| t.kind() == "type").and_then(|t| t.named_child(0)).map(|t| self.text(t).to_string()) {
                    add(s, "extends", self);
                }
            }
            (Lang::Python, "class") => {
                if let Some(a) = n.child_by_field_name("superclasses") {
                    let mut c = a.walk();
                    let names: Vec<String> = a.named_children(&mut c).filter_map(|x| self.tail(x, 0)).collect();
                    for s in names {
                        add(s, "extends", self);
                    }
                }
            }
            (Lang::Js | Lang::Ts | Lang::Tsx, "class" | "interface") => {
                let mut c = n.walk();
                for ch in n.children(&mut c) {
                    if ch.kind() == "class_heritage" || ch.kind() == "extends_type_clause" {
                        let mut c2 = ch.walk();
                        let mut found = Vec::new();
                        for h in ch.named_children(&mut c2) {
                            let (k, target) = match h.kind() {
                                "implements_clause" => ("implements", h),
                                "extends_clause" => ("extends", h),
                                _ => ("extends", h),
                            };
                            let mut c3 = target.walk();
                            for t in target.named_children(&mut c3) {
                                if let Some(s) = self.tail(t, 0).or_else(|| t.child_by_field_name("value").and_then(|v| self.tail(v, 0))) {
                                    found.push((s, k));
                                }
                            }
                            if h.kind() != "implements_clause" && h.kind() != "extends_clause"
                                && let Some(s) = self.tail(h, 0) {
                                    found.push((s, k));
                                }
                        }
                        for (s, k) in found {
                            add(s, k, self);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// `#` headings become nested symbols, so notes and docs are part of the graph too.
fn markdown(src: &[u8], out: &mut Parsed) {
    let text = String::from_utf8_lossy(src);
    let mut stack: Vec<(usize, usize)> = Vec::new(); // (level, sym index)
    let mut fence = false;
    let total = text.lines().count() as u32;
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || !line.starts_with('#') {
            continue;
        }
        let level = line.chars().take_while(|&c| c == '#').count();
        if level > 6 {
            continue;
        }
        let title = line[level..].trim();
        if title.is_empty() {
            continue;
        }
        while stack.last().is_some_and(|&(l, _)| l >= level) {
            let (_, idx) = stack.pop().unwrap();
            out.syms[idx].end = i as u32;
        }
        let parent = stack.last().map(|&(_, s)| s);
        out.syms.push(Sym { kind: "heading", name: clip(title, 120), line: i as u32 + 1, end: total, sig: clip(line, 120), parent, doc: String::new() });
        stack.push((level, out.syms.len() - 1));
    }
}

/// SQL files: tables with typed columns and foreign keys, views, indexes, functions, triggers. Read by hand
/// (no grammar): statements are split on `;` outside strings, comments and dollar quotes, then the CREATE
/// forms are matched on their tokens. Table names used by views, functions and triggers become references.
fn sql(src: &[u8], out: &mut Parsed) {
    // blank comments and string contents, keep newlines (line numbers) and quoted identifiers
    let mut clean: Vec<u8> = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        let keep = |b: u8| if b == b'\n' { b'\n' } else { b' ' };
        if c == b'-' && src.get(i + 1) == Some(&b'-') {
            while i < src.len() && src[i] != b'\n' {
                clean.push(b' ');
                i += 1;
            }
        } else if c == b'/' && src.get(i + 1) == Some(&b'*') {
            clean.extend_from_slice(b"  ");
            i += 2;
            while i < src.len() && !(src[i] == b'*' && src.get(i + 1) == Some(&b'/')) {
                clean.push(keep(src[i]));
                i += 1;
            }
            clean.extend_from_slice(b"  ");
            i += 2;
        } else if c == b'\'' {
            clean.push(b'\'');
            i += 1;
            while i < src.len() {
                if src[i] == b'\'' {
                    if src.get(i + 1) == Some(&b'\'') {
                        clean.extend_from_slice(b"  ");
                        i += 2;
                        continue;
                    }
                    break;
                }
                clean.push(keep(src[i]));
                i += 1;
            }
            clean.push(b'\'');
            i += 1;
        } else if c == b'$' && src[i + 1..].iter().position(|&b| b == b'$').is_some_and(|p| src[i + 1..i + 1 + p].iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')) {
            // $tag$ ... $tag$ : the body stays (tables it reads matter) but its `;` must not split statements
            let p = src[i + 1..].iter().position(|&b| b == b'$').unwrap();
            let tag = &src[i..i + p + 2];
            clean.extend_from_slice(tag);
            i += tag.len();
            while i < src.len() && !src[i..].starts_with(tag) {
                clean.push(if src[i] == b';' { b' ' } else { src[i] });
                i += 1;
            }
            if i < src.len() {
                clean.extend_from_slice(tag);
                i += tag.len();
            }
        } else {
            clean.push(c);
            i += 1;
        }
    }
    let text = String::from_utf8_lossy(&clean).into_owned();
    let mut line = 1u32;
    for stmt in text.split(';') {
        let first_line = line + stmt.chars().take_while(|c| c.is_whitespace()).filter(|&c| c == '\n').count() as u32;
        let end_line = line + stmt.matches('\n').count() as u32;
        line = end_line;
        sql_stmt(stmt.trim(), first_line, end_line, out);
    }
}

fn sql_tokens(s: &str) -> Vec<String> {
    let mut t = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in s.chars() {
        if let Some(q) = quote {
            cur.push(c);
            if c == q || (q == '[' && c == ']') {
                quote = None;
            }
        } else if c == '"' || c == '`' || c == '[' {
            quote = Some(if c == '[' { '[' } else { c });
            cur.push(c);
        } else if c.is_alphanumeric() || matches!(c, '_' | '$' | '.' | '#' | '@') {
            cur.push(c);
        } else {
            if !cur.is_empty() {
                t.push(std::mem::take(&mut cur));
            }
            if !c.is_whitespace() {
                t.push(c.to_string());
            }
        }
    }
    if !cur.is_empty() {
        t.push(cur);
    }
    t
}

/// `schema."Table"` -> Table
fn sql_ident(t: &str) -> String {
    t.rsplit('.').next().unwrap_or(t).trim_matches(['"', '`', '[', ']']).to_string()
}

fn sql_stmt(stmt: &str, line: u32, end: u32, out: &mut Parsed) {
    let tk = sql_tokens(stmt);
    let up = |i: usize| tk.get(i).map(|x| x.to_ascii_uppercase()).unwrap_or_default();
    if tk.is_empty() {
        return;
    }
    let sig = clip(stmt, 200);
    // tables a body reads or writes: after FROM / JOIN / INTO / UPDATE, also `FROM a, b`
    let table_refs = |from: usize, tk: &[String]| -> Vec<String> {
        let mut v = Vec::new();
        let mut i = from;
        while i < tk.len() {
            if matches!(tk[i].to_ascii_uppercase().as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE") {
                let mut j = i + 1;
                loop {
                    let Some(n) = tk.get(j) else { break };
                    if n == "(" || n.eq_ignore_ascii_case("select") || n.eq_ignore_ascii_case("only") && false {
                        break;
                    }
                    v.push(sql_ident(n));
                    // skip alias and look for a comma-joined next table
                    j += 1;
                    if tk.get(j).is_some_and(|a| a.eq_ignore_ascii_case("as")) {
                        j += 1;
                    }
                    if tk.get(j).is_some_and(|a| a != "," && !matches!(a.to_ascii_uppercase().as_str(), "WHERE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL" | "CROSS" | "ON" | "GROUP" | "ORDER" | "LIMIT" | "UNION" | "SET" | "VALUES" | "HAVING" | "WINDOW" | "RETURNING" | "SELECT") && a != ")") {
                        j += 1; // alias
                    }
                    if tk.get(j).is_some_and(|a| a == ",") {
                        j += 1;
                        continue;
                    }
                    break;
                }
                i = j;
            } else {
                i += 1;
            }
        }
        v
    };
    if up(0) == "ALTER" && up(1) == "TABLE" {
        // ALTER TABLE t ADD ... REFERENCES other(col)
        let mut i = 2;
        if up(i) == "ONLY" || up(i) == "IF" {
            i += if up(i) == "IF" { 3 } else { 1 };
        }
        let name = tk.get(i).map(|x| sql_ident(x)).unwrap_or_default();
        let owner = out.syms.iter().position(|s| s.kind == "table" && s.name == name);
        for w in 0..tk.len() {
            if up(w) == "REFERENCES"
                && let Some(t) = tk.get(w + 1) {
                    out.refs.push(Ref { src: owner, name: sql_ident(t), kind: "references", line, method: false });
                }
        }
        return;
    }
    if up(0) != "CREATE" {
        return;
    }
    let mut i = 1;
    while matches!(up(i).as_str(), "OR" | "REPLACE" | "TEMP" | "TEMPORARY" | "UNIQUE" | "MATERIALIZED" | "VIRTUAL" | "UNLOGGED" | "GLOBAL" | "LOCAL" | "RECURSIVE" | "DEFINER" | "ALGORITHM" | "OR ALTER" | "ALTER" | "CLUSTERED" | "NONCLUSTERED") {
        i += 1;
    }
    let kind = match up(i).as_str() {
        "TABLE" => "table",
        "VIEW" => "view",
        "INDEX" => "index",
        "FUNCTION" | "PROCEDURE" | "PROC" => "fn",
        "TRIGGER" => "trigger",
        _ => return,
    };
    i += 1;
    if up(i) == "IF" && up(i + 1) == "NOT" {
        i += 3;
    }
    let Some(name) = tk.get(i).map(|x| sql_ident(x)).filter(|n| !n.is_empty() && n != "(") else { return };
    i += 1;
    out.syms.push(Sym { kind, name, line, end, sig, parent: None, doc: String::new() });
    let me = out.syms.len() - 1;
    match kind {
        "table" => {
            let Some(open) = (i..tk.len()).find(|&k| tk[k] == "(") else { return };
            // split the column list on top level commas
            let mut depth = 0;
            let mut defs: Vec<Vec<&String>> = vec![Vec::new()];
            for t in &tk[open + 1..] {
                match t.as_str() {
                    "(" => depth += 1,
                    ")" if depth == 0 => break,
                    ")" => depth -= 1,
                    "," if depth == 0 => {
                        defs.push(Vec::new());
                        continue;
                    }
                    _ => {}
                }
                defs.last_mut().unwrap().push(t);
            }
            for d in defs {
                let Some(first) = d.first() else { continue };
                let f = first.to_ascii_uppercase();
                let refs_at = d.iter().position(|t| t.eq_ignore_ascii_case("references"));
                if let Some(r) = refs_at
                    && let Some(t) = d.get(r + 1) {
                        out.refs.push(Ref { src: Some(me), name: sql_ident(t), kind: "references", line, method: false });
                    }
                if matches!(f.as_str(), "CONSTRAINT" | "PRIMARY" | "FOREIGN" | "UNIQUE" | "CHECK" | "KEY" | "INDEX" | "EXCLUDE" | "LIKE" | "FULLTEXT" | "SPATIAL") {
                    continue;
                }
                let stop = ["NOT", "NULL", "PRIMARY", "REFERENCES", "DEFAULT", "UNIQUE", "CHECK", "CONSTRAINT", "GENERATED", "COLLATE", "AUTOINCREMENT", "AUTO_INCREMENT", "COMMENT", "IDENTITY", "ON"];
                let ty: Vec<&&String> = d[1..].iter().take_while(|t| !stop.contains(&t.to_ascii_uppercase().as_str())).collect();
                let tys: String = ty.iter().map(|t| t.as_str()).collect::<Vec<_>>().join("");
                if let Some(b) = ty.first() {
                    out.types.push(TypeUse { src: Some(me), name: b.to_ascii_lowercase(), role: "field", line, builtin: true });
                }
                out.members.push(Member { owner: me, kind: "column", name: sql_ident(first), ty: clip(&tys, 40), line });
            }
        }
        "view" | "fn" => {
            for t in table_refs(i, &tk) {
                out.refs.push(Ref { src: Some(me), name: t, kind: "references", line, method: false });
            }
        }
        "index" | "trigger" => {
            if let Some(on) = (i..tk.len()).find(|&k| up(k) == "ON")
                && let Some(t) = tk.get(on + 1) {
                    out.refs.push(Ref { src: Some(me), name: sql_ident(t), kind: "references", line, method: false });
                }
            if kind == "trigger" {
                if let Some(e) = (i..tk.len()).find(|&k| up(k) == "EXECUTE")
                    && let Some(f) = tk.get(e + 2) {
                        out.refs.push(Ref { src: Some(me), name: sql_ident(f), kind: "calls", line, method: false });
                    }
                for t in table_refs(i, &tk) {
                    out.refs.push(Ref { src: Some(me), name: t, kind: "references", line, method: false });
                }
            }
        }
        _ => {}
    }
}

/// does the declarator chain of `n` contain a node of this kind (a method prototype inside a class body)
fn has_kind(n: Node, kind: &str) -> bool {
    let mut d = n.child_by_field_name("declarator");
    for _ in 0..8 {
        match d {
            Some(x) if x.kind() == kind => return true,
            Some(x) => d = x.child_by_field_name("declarator").or_else(|| x.named_child(0)),
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(l: Lang, src: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        let p = parse(l, src.as_bytes(), "t");
        (p.syms.iter().map(|s| format!("{} {}", s.kind, s.name)).collect(), p.refs.iter().filter(|r| r.kind == "calls").map(|r| r.name.clone()).collect(), p.imports.iter().map(|i| i.0.clone()).collect())
    }

    /// Every language, once. `index` is an exhaustive match, so a new `Lang` variant does not compile until it is
    /// added there, and `all_list_is_complete` then fails until it is added to `ALL` and given a case.
    const ALL: &[Lang] = &[
        Lang::Rust, Lang::Python, Lang::Js, Lang::Ts, Lang::Tsx, Lang::Go, Lang::C, Lang::Cpp, Lang::Java, Lang::Bash, Lang::Cs, Lang::Ruby, Lang::Php, Lang::Kotlin, Lang::Lua, Lang::Gd, Lang::Swift, Lang::Scala, Lang::Zig, Lang::Elixir, Lang::Dart, Lang::Haskell, Lang::Ocaml, Lang::Julia, Lang::R, Lang::Hcl, Lang::Nix, Lang::Erlang, Lang::Powershell, Lang::Objc, Lang::Proto, Lang::Sql, Lang::Markdown, Lang::Ada, Lang::Cmake, Lang::Lisp, Lang::Crystal, Lang::Css, Lang::Cuda, Lang::D, Lang::Elisp, Lang::Elm, Lang::Fish, Lang::Fortran, Lang::Fsharp, Lang::Gleam, Lang::Glsl, Lang::Graphql, Lang::Groovy, Lang::Html, Lang::Json, Lang::Luau, Lang::Make, Lang::Nim, Lang::Odin, Lang::Pascal, Lang::Racket, Lang::Scheme, Lang::Solidity, Lang::Svelte, Lang::Sv, Lang::Toml, Lang::Verilog, Lang::Vhdl, Lang::Yaml, Lang::Xml, Lang::Ejs, Lang::Vb, Lang::Razor, Lang::Astro, Lang::Dm, Lang::Perl, Lang::Vue, Lang::Apex, Lang::Cobol, Lang::Liquid, Lang::Robot, Lang::Sln, Lang::Toc, Lang::Clojure, Lang::Dfm, Lang::DmData, Lang::Mli, Lang::Dockerfile,
    ];

    fn index(l: Lang) -> usize {
        match l {
            Lang::Rust => 0, Lang::Python => 1, Lang::Js => 2, Lang::Ts => 3, Lang::Tsx => 4, Lang::Go => 5, Lang::C => 6, Lang::Cpp => 7, Lang::Java => 8, Lang::Bash => 9, Lang::Cs => 10, Lang::Ruby => 11, Lang::Php => 12, Lang::Kotlin => 13, Lang::Lua => 14, Lang::Gd => 15, Lang::Swift => 16, Lang::Scala => 17, Lang::Zig => 18, Lang::Elixir => 19, Lang::Dart => 20, Lang::Haskell => 21, Lang::Ocaml => 22, Lang::Julia => 23, Lang::R => 24, Lang::Hcl => 25, Lang::Nix => 26, Lang::Erlang => 27, Lang::Powershell => 28, Lang::Objc => 29, Lang::Proto => 30, Lang::Sql => 31, Lang::Markdown => 32, Lang::Ada => 33, Lang::Cmake => 34, Lang::Lisp => 35, Lang::Crystal => 36, Lang::Css => 37, Lang::Cuda => 38, Lang::D => 39, Lang::Elisp => 40, Lang::Elm => 41, Lang::Fish => 42, Lang::Fortran => 43, Lang::Fsharp => 44, Lang::Gleam => 45, Lang::Glsl => 46, Lang::Graphql => 47, Lang::Groovy => 48, Lang::Html => 49, Lang::Json => 50, Lang::Luau => 51, Lang::Make => 52, Lang::Nim => 53, Lang::Odin => 54, Lang::Pascal => 55, Lang::Racket => 56, Lang::Scheme => 57, Lang::Solidity => 58, Lang::Svelte => 59, Lang::Sv => 60, Lang::Toml => 61, Lang::Verilog => 62, Lang::Vhdl => 63, Lang::Yaml => 64, Lang::Xml => 65, Lang::Ejs => 66, Lang::Vb => 67, Lang::Razor => 68, Lang::Astro => 69, Lang::Dm => 70, Lang::Perl => 71, Lang::Vue => 72, Lang::Apex => 73, Lang::Cobol => 74, Lang::Liquid => 75, Lang::Robot => 76, Lang::Sln => 77, Lang::Toc => 78, Lang::Clojure => 79, Lang::Dfm => 80, Lang::DmData => 81, Lang::Mli => 82, Lang::Dockerfile => 83,
        }
    }

    /// (language, source, symbols that must be found, calls, imports, "kind name" of extends / implements refs)
    type Case = (Lang, &'static str, &'static [&'static str], &'static [&'static str], &'static [&'static str], &'static [&'static str]);

    /// Markdown and SQL are read by hand, not by a grammar; they have cases too, so nothing is exempt.
    const CASES: &[Case] = &[
            (Lang::Perl, "package Dog;\nuse strict;\nuse parent -norequire, 'Animal';\nuse Foo::Bar qw(baz);\nrequire Other::Mod;\nsub speak { helper(1); $self->bark(2); }\nsub helper { 1 }\n", &["class Dog", "method speak", "method helper"], &["helper", "bark"], &["Animal", "Foo::Bar", "Other::Mod"], &["extends Animal"]),
            (Lang::Vue, "<template>\n  <MyButton @click=\"onSave\" />\n</template>\n<script>\nimport X from './X.vue'\nfunction onSave() { helper() }\nfunction helper() {}\n</script>\n", &["fn onSave", "fn helper"], &["helper", "MyButton", "onSave"], &["./X.vue"], &[]),
            (Lang::Apex, "public class Acct extends Base implements Iface {\n  public void save() { helper(); }\n  private void helper() {}\n}\n", &["class Acct", "method save", "method helper"], &["helper"], &[], &["extends Base", "implements Iface"]),
            (Lang::Cobol, "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. PAYROLL.\n       DATA DIVISION.\n       WORKING-STORAGE SECTION.\n       01 EMP-REC.\n          05 EMP-NAME PIC X(20).\n       COPY CUSTCOPY.\n       PROCEDURE DIVISION.\n       MAIN-PARA.\n           PERFORM CALC-PARA.\n           CALL \"TAXCALC\".\n           GO TO END-PARA.\n       CALC-PARA.\n           DISPLAY EMP-NAME.\n       END-PARA.\n           STOP RUN.\n", &["mod payroll", "struct emp-rec", "fn main-para", "fn calc-para", "fn end-para"], &["calc-para", "taxcalc", "end-para"], &["CUSTCOPY"], &[]),
            (Lang::Liquid, "{% layout 'theme' %}\n{% render 'card', product: p %}\n{% section 'header' %}\n{% assign total = 1 %}\n<script src=\"{{ 'app.js' | asset_url }}\"></script>\n", &["const total"], &[], &["layouts/theme", "snippets/card", "sections/header", "assets/app.js"], &[]),
            (Lang::Robot, "*** Settings ***\nResource    common.resource\nLibrary     Collections\n\n*** Variables ***\n${HOST}    localhost\n\n*** Test Cases ***\nLogin Works\n    Open Browser To Login\n    Given Valid Credentials\n\n*** Keywords ***\nOpen Browser To Login\n    Log    ${HOST}\n    Helper Step\n\nHelper Step\n    No Operation\n", &["const ${HOST}", "fn Login Works", "fn open browser to login", "fn helper step"], &["open browser to login", "valid credentials", "helper step", "log"], &["common.resource", "Collections"], &[]),
            (Lang::Sln, "Microsoft Visual Studio Solution File, Format Version 12.00\nProject(\"{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}\") = \"App\", \"src\\App\\App.csproj\", \"{AAAAAAAA-0000-0000-0000-000000000001}\"\n\tProjectSection(ProjectDependencies) = postProject\n\t\t{BBBBBBBB-0000-0000-0000-000000000002} = {BBBBBBBB-0000-0000-0000-000000000002}\n\tEndProjectSection\nEndProject\nProject(\"{FAE04EC0-301F-11D3-BF4B-00C04F79EFBC}\") = \"Lib\", \"src\\Lib\\Lib.csproj\", \"{BBBBBBBB-0000-0000-0000-000000000002}\"\nEndProject\n", &["project App", "project Lib"], &[], &["src/App/App.csproj", "src/Lib/Lib.csproj"], &["references Lib"]),
            (Lang::Toc, "## Interface: 110000\n## Title: Demo Addon\n## Dependencies: LibStub, Ace3\n## SavedVariables: DemoDB\nCore\\Init.lua\nUI.xml\n", &["mod Demo Addon", "const DemoDB"], &[], &["LibStub", "Ace3", "Core/Init.lua", "UI.xml"], &[]),
            (Lang::Clojure, "(ns demo.core\n  (:require [clojure.string :as str]\n            [demo.util :refer [helper]]))\n\n(defprotocol Speaker\n  (speak [this]))\n\n(defrecord Dog [name] Speaker\n  (speak [this] (helper name)))\n\n(defn greet [n]\n  (str/upper-case (helper n)))\n\n(def limit 10)\n", &["mod demo.core", "trait Speaker", "method speak", "struct Dog", "fn greet", "const limit"], &["helper", "upper-case"], &["clojure.string", "demo.util"], &["implements Speaker"]),
            (Lang::Dfm, "object Form1: TForm1\n  Caption = 'x'\n  OnCreate = FormCreate\n  object Button1: TButton\n    OnClick = Button1Click\n  end\nend\n", &["class TForm1", "section Button1"], &["FormCreate", "Button1Click"], &[], &[]),
            (Lang::DmData, "\"a\" = (/turf/floor,/obj/item{name = \"x\"},/area/hall)\n", &[], &[], &[], &["references floor", "references item", "references hall"]),
            (Lang::Mli, "val greet : string -> string\ntype t = A | B\nmodule type S = sig val x : int end\n", &["fn greet", "type t", "interface S"], &[], &[], &[]),
            (Lang::Dockerfile, "ARG BASE=alpine\nFROM alpine AS build\nENV APP_HOME=/app\nCOPY scripts/setup.sh /src/\nRUN make build\nFROM build AS final\nCOPY --from=build /src/out /bin/out\n", &["type build", "type final", "const BASE", "const APP_HOME"], &[], &["scripts/setup.sh"], &["extends alpine", "extends build", "references build"]),
            (Lang::Python, "import os\n\ndef boot():\n    key = os.environ[\"API_KEY\"]\n    url = os.getenv(\"DB_URL\", \"x\")\n    return key, url\n", &["fn boot"], &[], &[], &["requires_env API_KEY", "requires_env DB_URL"]),
            (Lang::Js, "const app = express();\nfunction list(req, res) {}\napp.get('/users', list);\nfunction boot() {\n  const port = process.env.PORT;\n  bus.emit('user:created', 1);\n  bus.on('user:created', list);\n  return config.get('server.timeout');\n}\n", &["fn list", "route GET /users", "event user:created"], &[], &[], &["handles list", "requires_env PORT", "emits user:created", "listens user:created", "reads_config server.timeout"]),
            (Lang::Python, "@app.route('/ping')\ndef ping():\n    return 'ok'\n\n@router.post('/items')\nasync def add_item():\n    pass\n", &["route GET /ping", "route POST /items"], &[], &[], &["handles ping", "handles add_item"]),
            (Lang::Go, "package main\n\nfunc main() {\n\tr.HandleFunc(\"/health\", health)\n\t_ = os.Getenv(\"HOME_DIR\")\n}\n\nfunc health() {}\n\nfunc TestHealth(t *testing.T) {}\n", &["route ANY /health"], &[], &[], &["handles health", "requires_env HOME_DIR"]),
            (Lang::Rust, "fn app() -> Router {\n    Router::new().route(\"/v1/ping\", get(ping_handler))\n}\n\nasync fn ping_handler() {}\n\nfn key() -> String { std::env::var(\"TOKEN_FILE\").unwrap() }\n", &["route GET /v1/ping"], &[], &[], &["handles ping_handler", "requires_env TOKEN_FILE"]),
            (Lang::Java, "class Ctl {\n  @GetMapping(\"/orders\")\n  public List<Order> orders() { return null; }\n}\n", &["route GET /orders"], &[], &[], &["handles orders"]),
            (Lang::Cs, "class Boot {\n  void Wire(IServiceCollection services) {\n    services.AddScoped<IMailer, SmtpMailer>();\n  }\n}\n", &["method Wire"], &[], &[], &["registers IMailer", "registers SmtpMailer"]),
            (Lang::Ruby, "get '/home', to: 'pages#show'\n", &["route GET /home"], &[], &[], &["handles show"]),
            (Lang::Yaml, "openapi: 3.0.0\npaths:\n  /x:\n    get:\n      operationId: listThings\njobs:\n  - uses: ./.github/actions/setup\n", &[], &[], &["./.github/actions/setup"], &["handles listThings"]),
            (Lang::Python, "def test_parse_header():\n    assert parse_header('x')\n", &["fn test_parse_header"], &[], &[], &["tests parse_header"]),
            (Lang::Swift, "import Foundation\nclass P: Base { func greet() -> String { return helper(name) } }\nfunc helper(_ s: String) -> String { return s }", &["class P", "method greet", "fn helper"], &["helper"], &["Foundation"], &[]),
            (Lang::Scala, "import a.b.c\ntrait G { def g(): String }\nclass P extends B { def g(): String = helper(x) }", &["trait G", "class P", "method g"], &["helper"], &["a.b.c"], &[]),
            (Lang::Zig, "const std = @import(\"std\");\npub fn helper(a: i32) i32 { return a; }\npub fn main() void { _ = helper(1); }", &["fn helper", "fn main"], &["helper"], &["std"], &[]),
            (Lang::Elixir, "defmodule P do\n  alias Foo.Bar\n  def greet(n) do\n    helper(n)\n  end\n  defp helper(s), do: s\nend", &["class P", "method greet", "method helper"], &["helper"], &["Foo.Bar"], &[]),
            (Lang::Dart, "import 'package:a/a.dart';\nclass P extends B { String g() { return helper(1); } }\nvoid main() { helper(2); }", &["class P", "method g", "fn main"], &["helper"], &["package:a/a.dart"], &[]),
            (Lang::Haskell, "import Data.List (sort)\ndata P = P { name :: String }\nhelper :: String -> String\nhelper s = s\nmain = print (helper \"a\")", &["struct P", "fn helper"], &["helper"], &["Data.List"], &[]),
            (Lang::Ocaml, "open Printf\nlet x = 1\nlet helper s = s\nlet greet p = helper p", &["fn helper", "fn greet"], &["helper"], &["Printf"], &[]),
            (Lang::Julia, "module M\nusing LinearAlgebra\nstruct Point\n  x::Int\nend\nfunction helper(s)\n  return s\nend\narea(p) = helper(p)\nend", &["mod M", "struct Point", "fn helper", "fn area"], &["helper"], &["LinearAlgebra"], &[]),
            (Lang::R, "library(dplyr)\nhelper <- function(s) { s }\ngreet <- function(p) { helper(p) }", &["fn helper", "fn greet"], &["helper"], &["dplyr"], &[]),
            (Lang::Hcl, "variable \"region\" {}\nresource \"aws_instance\" \"web\" {}\nmodule \"net\" { source = \"./net\" }", &["const region", "struct aws_instance.web", "mod net"], &[], &["./net"], &[]),
            (Lang::Nix, "let helper = s: s; in helper 1", &["fn helper"], &[], &[], &[]),
            (Lang::Erlang, "-module(p).\n-include(\"foo.hrl\").\ngreet(N) -> helper(N).\nhelper(S) -> S.", &["mod p", "fn greet", "fn helper"], &["helper"], &["foo.hrl"], &[]),
            (Lang::Powershell, "function Helper($s) { return $s }\nclass P { [string] Greet() { return Helper $this.Name } }", &["fn Helper", "class P", "method Greet"], &["Helper"], &[], &[]),
            (Lang::Objc, "#import \"Foo.h\"\n@interface P : B\n@end\n@implementation P\n- (int)greet { return [self helper]; }\n@end\nstatic int helper(void) { return 1; }", &["class P", "method greet", "fn helper"], &["helper"], &["Foo.h"], &[]),
            (Lang::Proto, "syntax = \"proto3\";\nimport \"o.proto\";\nmessage P { A a = 1; }\nenum C { X = 0; }\nservice G { rpc Hi (P) returns (P); }", &["struct P", "enum C", "trait G", "method Hi"], &[], &["o.proto"], &[]),
            (Lang::Ada, "with Ada.Text_IO;\npackage body Pkg is\n  procedure Main is\n  begin\n    Put_Line (\"x\");\n  end Main;\nend Pkg;", &["mod Pkg"], &["Put_Line"], &["Ada.Text_IO"], &[]),
            (Lang::Cmake, "function(helper x)\nendfunction()\nmacro(m)\nendmacro()\nhelper(1)\nadd_subdirectory(src)", &["fn helper", "macro m"], &["helper", "add_subdirectory"], &[], &[]),
            (Lang::Css, "@import \"a.css\";\n.card { color: red; }", &["rule .card"], &[], &["a.css"], &[]),
            (Lang::Cuda, "#include \"a.h\"\n__global__ void kern() {}\nint main() { kern(); }", &["fn kern", "fn main"], &["kern"], &["a.h"], &[]),
            (Lang::D, "import std.stdio;\nclass P { void greet() { helper(1); } }\nvoid helper(int a) {}", &["class P", "fn helper"], &["helper"], &["std.stdio"], &[]),
            (Lang::Fish, "function greet\n  helper 1\nend\nfunction helper\nend", &["fn greet", "fn helper"], &["helper"], &[], &[]),
            (Lang::Gleam, "import gleam/io\npub fn helper(a) { a }\npub fn main() { helper(1) }", &["fn helper", "fn main"], &["helper"], &["gleam/io"], &[]),
            (Lang::Glsl, "#include \"a.glsl\"\nstruct S { float x; };\nfloat helper(float a) { return a; }\nvoid main() { helper(1.0); }", &["struct S", "fn helper", "fn main"], &["helper"], &["a.glsl"], &[]),
            (Lang::Groovy, "import foo.Bar\nclass P { void greet() { helper(1) } }\nvoid helper(int a) {}", &["class P", "fn helper"], &["helper"], &["foo.Bar"], &[]),
            (Lang::Lisp, "(require :sb-posix)\n(ql:quickload :cl-ppcre)\n(defun helper (x) x)\n(defun greet (p) (let ((a 1)) (helper p)))\n(defstruct point x y)\n(defclass child (base) ())", &["fn helper", "fn greet", "struct point", "class child"], &["helper"], &["sb-posix", "cl-ppcre"], &[]),
            (Lang::Elisp, ";; NOTE: demo\n(require 'cl-lib)\n(defun helper (s) (let ((a 1)) (+ a 1)) s)\n(defun greet (p) (helper p) (if p (other p) nil))\n(defvar x 1)\n(cl-defun foo (a) (bar a))\n(mapcar #'helper lst)", &["fn helper", "fn greet", "const x", "fn foo", "note NOTE: demo"], &["helper", "other", "bar", "+"], &["cl-lib"], &[]),
            (Lang::Scheme, "(import (scheme base) (srfi 1))\n(define (helper s) s)\n(define (greet p) (let loop ((i 0)) (loop (+ i 1))) (helper p))", &["fn helper", "fn greet"], &["helper", "+"], &["scheme/base", "srfi/1"], &[]),
            (Lang::Luau, "local function helper(s) return s end\nfunction greet(p) return helper(p) end", &["fn helper", "fn greet"], &["helper"], &[], &[]),
            (Lang::Make, "include foo.mk\nCC = gcc\nall: clean\n\techo x\nclean:\n\trm x", &["const CC", "fn all", "fn clean"], &[], &["foo.mk"], &[]),
            (Lang::Odin, "package main\nimport \"core:fmt\"\nhelper :: proc() {}\nmain :: proc() { helper() }", &["fn helper", "fn main"], &["helper"], &["core:fmt"], &[]),
            (Lang::Racket, "#lang racket\n(require racket/list \"util.rkt\" (only-in racket/string string-join))\n(define (helper x) x)\n(define (greet p) (helper p) (cond [(null? p) (other p)] [else 1]))\n(struct point (x y))\n(struct pt3 point (z))", &["fn helper", "fn greet", "struct point", "struct pt3"], &["helper", "other"], &["racket/list", "util.rkt", "racket/string"], &[]),
            (Lang::Solidity, "import \"./a.sol\";\ninterface I { function f() external; }\ncontract P { function greet() public { helper(1); } }", &["interface I", "class P", "method greet"], &["helper"], &["./a.sol"], &[]),
            (Lang::Toml, "[package]\nname = \"x\"\n[dependencies]\na = 1", &["section package", "section dependencies"], &[], &[], &[]),
            (Lang::Vhdl, "library ieee;\nuse ieee.std_logic_1164.all;\nentity e is end e;\narchitecture a of e is begin end a;", &["struct e"], &[], &["ieee.std_logic_1164.all"], &[]),

        // hand-written rules
        (Lang::Rust, "use std::fmt;\nmod m;\nstruct S { a: i32 }\ntrait T { fn t(&self); }\nimpl T for S { fn t(&self) { helper(); } }\nfn helper() {}\nfn run(f: fn()) {}\nfn main() { run(helper); println!(\"x\"); }", &["struct S", "trait T", "impl S", "method t", "fn helper", "fn main"], &["helper", "run", "println!"], &["std::fmt", "mod:m"], &["implements T"]),
        (Lang::Python, "import os\nfrom a import b\nclass P(B):\n    def g(self):\n        helper(1)\ndef helper(x):\n    return x\nTABLE = {'k': helper}\n", &["class P", "method g", "fn helper"], &["helper"], &["os", "a"], &["extends B"]),
        (Lang::Js, "import x from './x';\nconst y = require('./y');\nclass A extends B { m() { helper(); } }\nfunction helper() {}\nexport * from './re';\nexport { q } from './re2';\nimport('./lazy');", &["class A", "method m", "fn helper"], &["helper"], &["./x", "./y", "./re", "./re2", "./lazy"], &["extends B"]),
        (Lang::Ts, "import { a } from './a';\ninterface I { x: number }\nclass C implements I { m(): void { helper(); } }\nfunction helper(): void {}", &["interface I", "class C", "method m", "fn helper"], &["helper"], &["./a"], &["implements I"]),
        (Lang::Tsx, "import React from 'react';\nfunction App() { return <div>{helper()}</div>; }\nfunction helper() { return 1; }", &["fn App", "fn helper"], &["helper"], &["react"], &[]),
        (Lang::Go, "package p\nimport \"fmt\"\ntype A struct { B; *C; name string }\ntype I interface { J; Foo() }\nfunc helper() {}\nfunc main() { fmt.Println(1); run(helper) }", &["struct A", "interface I", "fn helper", "fn main"], &["Println", "run", "helper"], &["fmt"], &["extends B", "extends C", "extends J"]),
        (Lang::C, "#include <stdio.h>\nstruct S { int a; };\nint helper(int x) { return x; }\nint main() { return helper(1); }", &["struct S", "fn helper", "fn main"], &["helper"], &["stdio.h"], &[]),
        (Lang::Cpp, "#include <vector>\nclass P : public B { void g() { helper(); } };\nvoid helper() {}\nint main() { return 0; }", &["class P", "method g", "fn helper", "fn main"], &["helper"], &["vector"], &["extends B"]),
        (Lang::Java, "import java.util.List;\nclass P extends B implements I { void g() { helper(); } }\ninterface I {}", &["class P", "method g", "interface I"], &["helper"], &["java.util.List"], &["extends B", "implements I"]),
        (Lang::Bash, "source ./lib.sh\nhelper() { echo hi; }\nhelper", &["fn helper"], &["helper", "echo"], &["./lib.sh"], &[]),
        (Lang::Cs, "using System;\nclass P : B { void G() { Helper(); } }", &["class P", "method G"], &["Helper"], &["System"], &["extends B"]),
        (Lang::Ruby, "require 'json'\nclass P < B\n  include M\n  def g\n    helper(1)\n  end\nend\ndef helper(x); end", &["class P", "method g", "fn helper"], &["helper"], &["json"], &["extends B", "implements M"]),
        (Lang::Php, "<?php\nuse A\\B;\nclass P extends Q implements I { function g() { helper(); } }\nfunction helper() {}", &["class P", "method g", "fn helper"], &["helper"], &["A\\B"], &["extends Q", "implements I"]),
        (Lang::Kotlin, "import a.b.C\nclass P : B(), I { fun g() { helper() } }\nfun helper() {}", &["class P", "method g", "fn helper"], &["helper"], &["a.b.C"], &["extends B", "implements I"]),
        (Lang::Lua, "local m = require('m')\nlocal function helper() end\nfunction P:greet() helper() end", &["fn helper"], &["helper"], &["m"], &[]),
        (Lang::Gd, "extends Node\nclass_name P\nfunc g():\n\thelper()\nfunc helper():\n\tpass", &["class P"], &["helper"], &[], &["extends Node"]),
        (Lang::Markdown, "# Title\ntext\n## Sub\n", &["heading Title", "heading Sub"], &[], &[], &[]),
        (Lang::Sql, "CREATE TABLE users (id INT PRIMARY KEY);\nCREATE VIEW v AS SELECT id FROM users;\n", &["table users", "view v"], &[], &[], &[]),
        // languages whose rules were thin
        (Lang::Crystal, "require \"json\"\nmodule M\n  abstract class Base\n    abstract def run\n  end\n  class P < Base\n    include Comparable(P)\n    def greet(n : String) : String\n      helper(n)\n    end\n  end\n  struct Pt\n  end\n  enum Color\n    Red\n  end\n  alias Id = Int32\n  macro m(a)\n  end\nend\ndef helper(s)\n  s.upcase\nend\nhelper(\"a\")\n", &["mod M", "class Base", "class P", "method greet", "struct Pt", "enum Color", "type Id", "macro m", "fn helper"], &["helper", "upcase"], &["json"], &["extends Base", "implements Comparable"]),
        (Lang::Elm, "module Main exposing (main)\nimport Html exposing (text)\ntype alias P = { name : String }\ntype Msg = A | B\nhelper : String -> String\nhelper s = s\nmain = text (helper \"a\")\nport out : String -> Cmd msg\n", &["mod Main", "type P", "enum Msg", "fn helper", "fn main", "fn out"], &["helper", "text"], &["Html"], &[]),
        (Lang::Fortran, "module m\n  use iso_fortran_env\n  type, extends(base) :: pt\n    integer :: x\n  end type\ncontains\n  function helper(s) result(r)\n    integer :: s, r\n    r = s\n  end function\n  subroutine Greet(p)\n    integer :: p\n    call other(p)\n    p = helper(p)\n  end subroutine\nend module\nprogram main\n  use m\n  call GREET(1)\nend program\n", &["mod m", "struct pt", "fn helper", "fn greet", "fn main"], &["other", "helper", "greet"], &["iso_fortran_env", "m"], &["extends base"]),
        (Lang::Fsharp, "module M\nopen System\ntype P = { Name: string }\ntype Shape =\n  | Circle of float\ntype Animal() =\n  abstract Speak : unit -> string\ntype Dog() =\n  inherit Animal()\n  interface IDisposable with\n    member this.Dispose() = ()\n  member this.G() = helper 1\nlet helper (s: string) = s\nlet greet p = helper p |> printfn \"%s\"\n", &["mod M", "struct P", "enum Shape", "class Dog", "method G", "fn helper", "fn greet"], &["helper", "printfn"], &["System"], &["extends Animal", "implements IDisposable"]),
        (Lang::Graphql, "# NOTE: schema\ninterface Node { id: ID! }\ntype User implements Node & Other { id: ID! posts(first: Int): [Post!]! }\nenum Role { A B }\nunion U = User | Post\nextend type User { x: Int }\nquery Q($id: ID!) { user(id: $id) { ...F } }\nfragment F on User { id }\n", &["trait Node", "struct User", "enum Role", "type U", "impl User", "fn Q", "fn F", "note NOTE: schema"], &["F"], &[], &["implements Node", "implements Other"]),
        (Lang::Html, "<html><head>\n<link rel=\"stylesheet\" href=\"app.css\">\n<script src=\"app.js\"></script>\n<style>.card { color: red; }</style>\n<script type=\"module\">\nimport { x } from './mod.js';\nfunction boot() { start(); }\n</script>\n</head><body>\n<div id=\"main\"><my-widget onclick=\"boot()\"></my-widget></div>\n</body></html>\n", &["rule .card", "fn boot", "section #main"], &["start", "my-widget", "boot"], &["app.css", "app.js", "./mod.js"], &[]),
        (Lang::Svelte, "<script lang=\"ts\">\n  import Child from './Child.svelte';\n  function greet() { helper(name); }\n</script>\n<Child {name} />\n<button on:click={greet}>x</button>\n<style>\n  .a { color: red; }\n</style>\n", &["fn greet", "rule .a"], &["helper", "Child", "greet"], &["./Child.svelte"], &[]),
        (Lang::Json, "{\"name\": \"x\", \"scripts\": {\"build\": \"tsc\"}, \"extends\": \"./base.json\", \"list\": [{\"k\": 2}]}", &["section name", "section scripts", "section scripts.build", "section list.k"], &[], &["./base.json"], &[]),
        (Lang::Yaml, "name: ci\njobs:\n  build:\n    steps:\n      - uses: actions/checkout@v4\n      - run: make\n", &["section name", "section jobs", "section jobs.build", "section jobs.build.steps"], &[], &["actions/checkout@v4"], &[]),
        (Lang::Nim, "import strutils, std/[os, tables]\nfrom sequtils import map\ntype\n  Base = ref object of RootObj\n  P = object of Base\n    name: string\n  Color = enum Red, Green\nproc helper(s: string): string = s\nproc greet(p: P): string =\n  helper(p.name)\ntemplate tpl(x) = x\necho greet(P())\n", &["class Base", "class P", "enum Color", "fn helper", "fn greet", "macro tpl"], &["helper", "greet"], &["strutils", "std/os", "std/tables", "sequtils"], &["extends Base"]),
        (Lang::Pascal, "program Demo;\nuses SysUtils, Classes;\ntype\n  IFoo = interface\n    procedure Do1;\n  end;\n  TBar = class(TObject, IFoo)\n    constructor Create;\n  end;\n  TRec = record a: Integer; end;\nconstructor TBar.Create;\nbegin Helper(2); end;\nprocedure Helper(x: Integer);\nbegin Writeln(x); end;\nbegin Helper(1); end.\n", &["interface IFoo", "method Do1", "class TBar", "method Create", "struct TRec", "fn Helper"], &["Helper", "Writeln"], &["SysUtils", "Classes"], &["extends TObject", "implements IFoo"]),
        (Lang::Sv, "`include \"a.svh\"\npackage pk;\n  function int helper(int s); return s; endfunction\nendpackage\nmodule m(input clk);\n  import pk::*;\n  sub u1 (.a(clk));\n  initial begin $display(\"x\"); helper(1); end\nendmodule\nclass B; endclass\nclass C extends B; function void run(); helper(1); endfunction endclass\ninterface ifc; endinterface\n", &["mod pk", "fn helper", "struct m", "class B", "class C", "method run", "interface ifc"], &["sub", "helper"], &["a.svh", "pk"], &["extends B"]),
        (Lang::Verilog, "`include \"a.vh\"\nmodule m(input clk, output reg q);\n  sub u1 (.a(clk));\n  function integer helper(input integer s); helper = s; endfunction\n  task t; begin end endtask\n  always @(posedge clk) q <= helper(1);\nendmodule\n", &["struct m", "method helper", "method t"], &["sub", "helper"], &["a.vh"], &[]),
        // grammars added for the languages the original covers and we did not
        (Lang::Xml, "<Project Sdk=\"Microsoft.NET.Sdk\">\n  <!-- NOTE: demo -->\n  <ItemGroup>\n    <PackageReference Include=\"Newtonsoft.Json\" Version=\"13.0\" />\n    <ProjectReference Include=\"..\\Lib\\Lib.csproj\" />\n  </ItemGroup>\n</Project>\n", &["note NOTE: demo"], &[], &["Microsoft.NET.Sdk", "Newtonsoft.Json", "..\\Lib\\Lib.csproj"], &[]),
        (Lang::Ejs, "<h1><%= title %></h1>\n<% function fmt(x) { return x; } %>\n<% items.forEach(function(i) { helper(fmt(i)); }) %>\n<%- include('partials/head') %>\n", &["fn fmt"], &["helper", "fmt"], &["partials/head"], &[]),
        (Lang::Vb, "Imports System.IO\nNamespace Demo\n  Public Class P\n    Inherits B\n    Implements IFoo, IBar\n    Public Sub Greet()\n      Helper(1)\n    End Sub\n    Public Function Helper(x As Integer) As Integer\n      Return x\n    End Function\n  End Class\n  Module M\n  End Module\nEnd Namespace\n", &["mod Demo", "class P", "method Greet", "method Helper", "mod M"], &["Helper"], &["System.IO"], &["extends B", "implements IFoo", "implements IBar"]),
        (Lang::Razor, "@using System.Linq\n@model Foo\n@functions {\n  string Helper(string s) { return s; }\n}\n<div>@Helper(\"a\")</div>\n@{ var x = Other(1); }\n", &["fn Helper"], &["Helper", "Other"], &["System.Linq"], &[]),
        (Lang::Astro, "---\nimport Layout from '../layouts/Layout.astro';\nconst x = helper(1);\nfunction helper(n) { return n; }\n---\n<Layout title=\"x\"><h1>{x}</h1></Layout>\n", &["fn helper"], &["helper", "Layout"], &["../layouts/Layout.astro"], &[]),
        (Lang::Dm, "#include \"other.dm\"\n/mob/player\n\tproc/Greet()\n\t\thelper(1)\n/proc/helper(n)\n\treturn n\n/datum/thing/New()\n\t..()\n", &["class mob", "class player", "method Greet", "fn helper", "method New"], &["helper"], &["other.dm"], &["extends mob", "extends datum"]),
    ];

    #[test]
    fn all_list_is_complete() {
        assert_eq!(ALL.len(), ALL.iter().map(|l| index(*l)).max().unwrap() + 1, "a Lang variant is missing from ALL");
        for (i, l) in ALL.iter().enumerate() {
            assert_eq!(index(*l), i, "{l:?} is out of place in ALL");
        }
    }

    #[test]
    fn every_language_has_a_case() {
        let missing: Vec<_> = ALL.iter().filter(|l| !CASES.iter().any(|c| c.0 == **l)).collect();
        assert!(missing.is_empty(), "no case for {missing:?}");
    }

    #[test]
    fn cases_hold() {
        for (l, src, syms, calls, imps, bases) in CASES {
            let (s, c, i) = names(*l, src);
            for want in *syms {
                assert!(s.iter().any(|x| x == want), "{l:?}: symbol {want} not in {s:?}");
            }
            for want in *calls {
                assert!(c.iter().any(|x| x == want), "{l:?}: call {want} not in {c:?}");
            }
            for want in *imps {
                assert!(i.iter().any(|x| x == want), "{l:?}: import {want} not in {i:?}");
            }
            let p = parse(*l, src.as_bytes(), "t");
            let b: Vec<String> = p.refs.iter().filter(|r| r.kind != "calls").map(|r| format!("{} {}", r.kind, r.name)).collect();
            for want in *bases {
                assert!(b.iter().any(|x| x == want), "{l:?}: ref {want} not in {b:?}");
            }
        }
    }

    /// "kind name" of every ref that is not a plain call, "note" / "cite" symbols, and calls, for one source
    fn edges(l: Lang, src: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        let p = parse(l, src.as_bytes(), "t");
        (
            p.refs.iter().filter(|r| r.kind != "calls").map(|r| format!("{} {}", r.kind, r.name)).collect(),
            p.syms.iter().filter(|s| matches!(s.kind, "note" | "cite")).map(|s| format!("{} {}", s.kind, s.name)).collect(),
            p.refs.iter().filter(|r| r.kind == "calls").map(|r| r.name.clone()).collect(),
        )
    }

    #[test]
    fn inheritance_in_the_thin_languages() {
        let cases: &[(Lang, &str, &[&str])] = &[
            (Lang::Objc, "@interface P : B <Proto1>\n@end\n", &["extends B", "implements Proto1"]),
            (Lang::Julia, "abstract type Shape end\nstruct Circle{T} <: Shape\n  r::T\nend\n", &["extends Shape"]),
            (Lang::Haskell, "class Shape a where\n  area :: a -> Double\ndata P = P Int deriving (Show, Eq)\ninstance Shape P where\n  area _ = 1\n", &["implements Shape", "implements Show", "implements Eq"]),
            (Lang::Erlang, "-module(p).\n-behaviour(gen_server).\n", &["implements gen_server"]),
            (Lang::Elixir, "defmodule P do\n  @behaviour Foo\n  use GenServer\nend\ndefimpl Proto, for: P do\nend\n", &["implements Foo", "implements GenServer", "implements Proto"]),
            (Lang::Powershell, "class P : Base, IFoo { }\n", &["extends Base", "implements IFoo"]),
            (Lang::Scala, "class P extends B with G with H { }\n", &["extends B", "implements G", "implements H"]),
            (Lang::Groovy, "class P extends B implements I, J { }\ninterface K extends L {}\n", &["extends B", "implements I", "implements J", "extends L"]),
            (Lang::Fortran, "module m\n  type, extends(base) :: pt\n  end type\nend module\n", &["extends base"]),
            (Lang::Pascal, "unit u;\ninterface\ntype\n  TBar = class(TObject, IFoo)\n  end;\nimplementation\nend.\n", &["extends TObject", "implements IFoo"]),
            (Lang::Graphql, "type User implements Node & Other { id: ID }\n", &["implements Node", "implements Other"]),
            (Lang::Sv, "class B; endclass\nclass C extends B; endclass\n", &["extends B"]),
            (Lang::Fsharp, "type Dog() =\n  inherit Animal()\n  interface IDisposable with\n    member this.Dispose() = ()\n", &["extends Animal", "implements IDisposable"]),
            (Lang::Go, "package p\ntype A struct { B; *pkg.C }\ntype I interface { J }\n", &["extends B", "extends C", "extends J"]),
            (Lang::Nim, "type\n  P = object of Base\n", &["extends Base"]),
            (Lang::Crystal, "class P < Base\n  include Comparable(P)\nend\n", &["extends Base", "implements Comparable"]),
            (Lang::Racket, "(struct pt3 point (z))\n", &["extends point"]),
            (Lang::Lisp, "(defclass child (base mixin) ())\n", &["extends base", "implements mixin"]),
        ];
        for (l, src, want) in cases {
            let (e, _, _) = edges(*l, src);
            for w in *want {
                assert!(e.iter().any(|x| x == w), "{l:?}: {w} not in {e:?}");
            }
        }
    }

    #[test]
    fn rationale_comments_and_citations_become_symbols() {
        let (_, notes, _) = edges(Lang::Python, "# NOTE: keep the order\n# see ADR 11 and rfc-793\ndef f():\n    # HACK: wait for the lock\n    pass\n");
        assert!(notes.contains(&"note NOTE: keep the order".to_string()), "{notes:?}");
        assert!(notes.contains(&"note HACK: wait for the lock".to_string()), "{notes:?}");
        assert!(notes.contains(&"cite ADR-0011".to_string()), "{notes:?}");
        assert!(notes.contains(&"cite RFC-793".to_string()), "{notes:?}");
        // an ordinary comment is not a note, and a word that merely contains `adr` is not a citation
        let (_, notes, _) = edges(Lang::Rust, "// just a comment about the address\nfn f() {}\n");
        assert!(notes.is_empty(), "{notes:?}");
        let (_, notes, _) = edges(Lang::Js, "/* WHY: the API is flaky */\nfunction f() {}\n");
        assert_eq!(notes, vec!["note WHY: the API is flaky".to_string()]);
    }

    #[test]
    fn a_function_used_as_a_value_is_called_through_its_name() {
        let (_, _, calls) = edges(Lang::Python, "def helper(x):\n    return x\nHANDLERS = {'a': helper}\ndef run(f):\n    return f\ndef main():\n    run(helper)\n");
        assert_eq!(calls.iter().filter(|c| *c == "helper").count(), 2, "{calls:?}");
        // an argument that names nothing defined in the file stays out
        let (_, _, calls) = edges(Lang::Js, "function main(a) { go(a, unknown); }\n");
        assert!(!calls.iter().any(|c| c == "unknown" || c == "a"), "{calls:?}");
    }

    #[test]
    fn xaml_classes_names_and_handlers() {
        let src = "<Window x:Class=\"App.MainWindow\" xmlns:x=\"x\" xmlns:local=\"l\">\n  <Button x:Name=\"Go\" Click=\"OnGo\" />\n  <local:Gauge />\n  <ResourceDictionary Source=\"Styles.xaml\" />\n</Window>\n";
        let p = parse(Lang::Xml, src.as_bytes(), "t");
        let s: Vec<String> = p.syms.iter().map(|s| format!("{} {}", s.kind, s.name)).collect();
        assert!(s.contains(&"class App.MainWindow".to_string()) && s.contains(&"section Go".to_string()), "{s:?}");
        let c: Vec<&str> = p.refs.iter().filter(|r| r.kind == "calls").map(|r| r.name.as_str()).collect();
        assert!(c.contains(&"OnGo") && c.contains(&"Gauge"), "{c:?}");
        assert!(p.imports.iter().any(|i| i.0 == "Styles.xaml"), "{:?}", p.imports);
    }

    #[test]
    fn extensions_map_to_a_language() {
        for (f, l) in [("a.csproj", Lang::Xml), ("a.xaml", Lang::Xml), ("a.ejs", Lang::Ejs), ("a.vb", Lang::Vb), ("a.cshtml", Lang::Razor), ("a.astro", Lang::Astro), ("a.dm", Lang::Dm), ("a.ino", Lang::Cpp), ("a.metal", Lang::Cpp), ("a.mm", Lang::Objc), ("a.ets", Lang::Ts), ("a.escript", Lang::Erlang), ("a.psd1", Lang::Powershell), ("a.mdx", Lang::Markdown)] {
            assert_eq!(Lang::from_path(f), Some(l), "{f}");
        }
    }

    /// CODE_EXTENSIONS of the original graphify (detect.py, v0.9.133), without the dot: every one must map to a language
    const ORIGINAL_CODE_EXTENSIONS: &[&str] = &[
        "py", "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "ejs", "ets", "go", "rs", "vb", "liquid", "css", "cbl", "cob", "cobol", "cpy", "java", "groovy", "gradle", "cpp", "cc", "cxx", "c", "h", "hpp", "cu", "cuh", "metal", "ino", "rb", "rake", "swift", "kt", "kts", "cs", "scala", "php", "lua", "luau", "toc", "zig", "ps1", "psm1", "psd1", "ex", "exs", "m", "mm", "ml", "mli", "jl", "vue", "svelte", "astro", "dart", "v", "sv", "svh", "vh", "sql", "r", "f", "F", "f90", "F90", "f95", "F95", "f03", "F03", "f08", "F08", "pas", "pp", "dpr", "dpk", "lpr", "inc", "dfm", "lfm", "lpk", "sh", "bash", "json", "yaml", "yml", "tf", "tfvars", "hcl", "dm", "dme", "dmi", "dmm", "dmf", "sln", "slnx", "csproj", "fsproj", "vbproj", "xaml", "razor", "cshtml", "cls", "trigger", "lisp", "cl", "lsp", "asd", "robot", "resource", "sol", "erl", "hrl", "escript",
    ];

    #[test]
    fn every_extension_of_the_original_graphify_maps_to_a_language() {
        assert_eq!(ORIGINAL_CODE_EXTENSIONS.len(), 117);
        let missing: Vec<&str> = ORIGINAL_CODE_EXTENSIONS.iter().copied().filter(|e| Lang::from_path(&format!("dir/file.{e}")).is_none()).collect();
        assert!(missing.is_empty(), "{} of 117 extensions of the original are not mapped: {:?}", missing.len(), missing);
    }

    #[test]
    fn extensions_ignore_case_where_the_original_does() {
        for f in ["A.F90", "a.F", "a.F03", "A.PY", "a.RS"] {
            assert!(Lang::from_path(f).is_some(), "{f}");
        }
        assert_eq!(Lang::from_path("a.F90"), Lang::from_path("a.f90"));
    }

    #[test]
    #[ignore]
    fn probe() {
        let f = std::env::var("PROBE").unwrap();
        let src = std::fs::read(&f).unwrap();
        let l = Lang::from_path(&f).unwrap();
        let p = parse(l, &src, &f);
        for (i, s) in p.syms.iter().enumerate() {
            println!("SYM {i} {} {} L{}-{} parent={:?}", s.kind, s.name, s.line, s.end, s.parent);
        }
        for r in &p.refs {
            println!("REF {:?} {} {} L{} method={}", r.src, r.kind, r.name, r.line, r.method);
        }
        for i in &p.imports {
            println!("IMP {} L{}", i.0, i.1);
        }
        for t in &p.types {
            println!("TYP {:?} {} {} builtin={}", t.src, t.name, t.role, t.builtin);
        }
    }
}
