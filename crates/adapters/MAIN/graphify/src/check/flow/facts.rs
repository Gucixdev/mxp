//! What the analyses know about library functions: which allocate, free, copy, read from outside, or run what they are
//! given. Names are matched after the path is cut to its last two segments (`fs::read_to_string`) or one (`free`).
//! Everything not listed is an unknown call: its pointer arguments are assumed to escape and its result is unconstrained.

use super::dom::Iv;
use super::ir::Ty;

pub const CMD: usize = 0;
pub const SQL: usize = 1;
pub const PATH: usize = 2;
pub const FMT: usize = 3;
pub const SIZE: usize = 4;
pub const EVAL: usize = 5;
pub const NKIND: usize = 6;

pub fn kind_name(k: usize) -> &'static str {
    ["command", "SQL", "path", "format string", "size", "eval"][k.min(5)]
}

/// last one and last two segments of a call name written with `::`, `.` or `->`
pub fn segs(name: &str) -> (&str, String) {
    let parts: Vec<&str> = name.split(['.', ':']).filter(|s| !s.is_empty()).collect();
    let last = parts.last().copied().unwrap_or(name);
    let two = if parts.len() >= 2 { format!("{}::{}", parts[parts.len() - 2], last) } else { last.to_string() };
    (last, two)
}

#[derive(Clone, Copy, Debug)]
pub struct Alloc {
    /// argument that is the byte size, and the one multiplied with it (calloc)
    pub size: Option<usize>,
    pub count: Option<usize>,
    pub nullable: bool,
    /// the result is the argument-0 block moved (realloc)
    pub moves: bool,
}

pub fn alloc(name: &str) -> Option<Alloc> {
    let (l, _) = segs(name);
    Some(match l {
        "malloc" | "xmalloc" | "g_malloc" | "OPENSSL_malloc" | "kmalloc" | "aligned_alloc" | "valloc" | "pvalloc" => Alloc { size: Some(if l == "aligned_alloc" { 1 } else { 0 }), count: None, nullable: l != "xmalloc" && l != "g_malloc", moves: false },
        "calloc" | "kcalloc" => Alloc { size: Some(1), count: Some(0), nullable: true, moves: false },
        "realloc" | "reallocf" => Alloc { size: Some(1), count: None, nullable: true, moves: true },
        "strdup" | "strndup" | "xstrdup" | "wcsdup" => Alloc { size: None, count: None, nullable: l != "xstrdup", moves: false },
        "asprintf" | "vasprintf" => return None,
        // only the C++ operator, which the lowering names bare: `Command::new` is not an allocation
        "new" | "new[]" if name == l => Alloc { size: None, count: None, nullable: false, moves: false },
        _ => return None,
    })
}

/// index of the argument a deallocator frees
pub fn free_arg(name: &str) -> Option<usize> {
    let (l, _) = segs(name);
    match l {
        "free" | "cfree" | "xfree" | "g_free" | "kfree" | "OPENSSL_free" | "delete" | "delete[]" => Some(0),
        _ => None,
    }
}

/// libc functions that return NULL on failure and whose result is dereferenced without a check surprisingly often
pub fn null_ret(name: &str) -> bool {
    let (l, _) = segs(name);
    matches!(l, "fopen" | "fdopen" | "freopen" | "popen" | "tmpfile" | "getenv" | "strchr" | "strrchr" | "strstr" | "strpbrk" | "memchr" | "bsearch" | "opendir" | "dlopen" | "dlsym" | "localtime" | "gmtime" | "getpwnam" | "getpwuid" | "fgets" | "strtok" | "getcwd" | "mmap_null" | "SDL_CreateWindow" | "realpath")
}

/// pointer arguments the callee reads or writes through: a NULL or freed value there is a bug
pub fn derefs(name: &str) -> &'static [usize] {
    let (l, _) = segs(name);
    match l {
        "fgets" => &[2],
        "fclose" | "fflush" | "fseek" | "ftell" | "fgetc" | "getc" | "feof" | "ferror" | "rewind" | "pclose" | "closedir" | "readdir" | "fprintf" | "fscanf" | "fileno" => &[0],
        "fread" | "fwrite" => &[3],
        "fputs" | "fputc" | "putc" => &[1],
        "strlen" | "puts" | "atoi" | "atol" | "atof" | "strtol" | "strtoul" | "strdup" | "printf_s" | "opendir" | "fopen" | "stat" | "access" | "unlink" => &[0],
        "strcmp" | "strncmp" | "strcasecmp" | "strstr" | "strspn" | "strcspn" => &[0, 1],
        _ => &[],
    }
}

pub fn noreturn(name: &str) -> bool {
    let (l, two) = segs(name);
    matches!(l, "exit" | "_exit" | "_Exit" | "abort" | "quick_exit" | "pthread_exit" | "longjmp" | "panic" | "unreachable" | "todo" | "unimplemented" | "die" | "fatal") || matches!(two.as_str(), "process::exit" | "os::Exit" | "log::Fatal" | "log::Fatalf" | "log::Panic")
}

#[derive(Clone, Copy, Debug)]
pub struct CopySpec {
    pub dst: usize,
    /// length argument, in bytes (the product of two for fread)
    pub len: Option<usize>,
    pub len2: Option<usize>,
    pub src: Option<usize>,
    /// the destination is written with data the call reads from outside
    pub reads_ext: bool,
    /// no length: the whole source string is copied
    pub unbounded: bool,
}

pub fn copy(name: &str) -> Option<CopySpec> {
    let (l, _) = segs(name);
    let c = |dst, len, src| CopySpec { dst, len, len2: None, src, reads_ext: false, unbounded: false };
    Some(match l {
        "memcpy" | "memmove" | "bcopy" | "memcpy_s" => c(0, Some(2), Some(1)),
        "memset" => c(0, Some(2), None),
        "strncpy" | "strncat" | "stpncpy" => c(0, Some(2), Some(1)),
        "snprintf" | "vsnprintf" => CopySpec { dst: 0, len: Some(1), len2: None, src: Some(2), reads_ext: false, unbounded: false },
        "fgets" => CopySpec { reads_ext: true, ..c(0, Some(1), None) },
        "read" | "pread" | "recv" | "recvfrom" => CopySpec { reads_ext: true, ..c(1, Some(2), None) },
        "fread" => CopySpec { reads_ext: true, len2: Some(2), ..c(0, Some(1), None) },
        "strcpy" | "strcat" | "stpcpy" | "wcscpy" => CopySpec { unbounded: true, ..c(0, None, Some(1)) },
        "sprintf" | "vsprintf" => CopySpec { unbounded: true, ..c(0, None, Some(1)) },
        "gets" => CopySpec { unbounded: true, reads_ext: true, ..c(0, None, None) },
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    /// the result is data from outside
    Ret,
    /// these argument indexes (and all after, when `rest`) are filled with data from outside
    Args(usize, bool),
}

pub fn source(name: &str) -> Option<(Src, u64)> {
    let (l, two) = segs(name);
    use super::dom::{T_DATA, T_NUM};
    Some(match (l, two.as_str()) {
        ("getenv", _) | ("secure_getenv", _) | ("getchar", _) | ("getc", _) | ("fgetc", _) | ("readline", _) => (Src::Ret, T_DATA),
        ("gets", _) | ("fgets", _) | ("getline", _) | ("getdelim", _) | ("fread", _) => (Src::Args(0, false), T_DATA),
        ("read", _) | ("pread", _) | ("recv", _) | ("recvfrom", _) | ("readlink", _) => (Src::Args(1, false), T_DATA),
        ("scanf", _) | ("__isoc99_scanf", _) => (Src::Args(1, true), T_DATA),
        ("fscanf", _) => (Src::Args(2, true), T_DATA),
        ("rand", _) | ("random", _) | ("time", _) => (Src::Ret, T_NUM),
        (_, "env::var") | (_, "env::args") | (_, "env::var_os") | (_, "env::args_os") | (_, "env::current_dir") => (Src::Ret, T_DATA),
        ("read_line", _) | ("read_to_string", _) | ("read_to_end", _) | ("read_exact", _) => (Src::Args(0, false), T_DATA),
        (_, "fs::read_to_string") | (_, "fs::read") => (Src::Ret, T_DATA),
        (_, "os::Getenv") | (_, "os::LookupEnv") | (_, "os::Environ") | (_, "ioutil::ReadAll") | (_, "io::ReadAll") | (_, "os::ReadFile") | (_, "ioutil::ReadFile") => (Src::Ret, T_DATA),
        ("FormValue", _) | ("PostFormValue", _) | ("ReadString", _) | ("ReadLine", _) | ("ReadBytes", _) | ("Scan", _) | ("Scanln", _) | ("Scanf", _) => (Src::Ret, T_DATA),
        (_, "Header::Get") | (_, "Query::Get") | (_, "Params::ByName") | (_, "Vars::Get") | (_, "Cookie::Value") => (Src::Ret, T_DATA),
        ("QueryParam", _) | ("Param", _) | ("PostForm", _) | ("GetQuery", _) | ("DefaultQuery", _) => (Src::Ret, T_DATA),
        ("input", _) | ("raw_input", _) | ("readLine", _) | ("readlines", _) | ("prompt", _) => (Src::Ret, T_DATA),
        _ => return None,
    })
}

/// result is a number parsed from text: command, SQL, path and format sinks no longer see the content
pub fn num_parse(name: &str) -> bool {
    let (l, _) = segs(name);
    matches!(l, "atoi" | "atol" | "atoll" | "atof" | "strtol" | "strtoul" | "strtoll" | "strtoull" | "strtod" | "strtof" | "parse" | "ParseInt" | "ParseUint" | "Atoi" | "ParseFloat" | "int" | "float" | "parseInt" | "parseFloat" | "Number" | "intval" | "stoi" | "stol" | "stoul" | "stoll" | "from_str_radix" | "to_i" | "to_f" | "toInt" | "toLong" | "valueOf")
}

/// functions whose result is safe for the sinks: it was quoted, escaped, reduced to a base name or checked
pub fn sanitizer(name: &str) -> bool {
    let (l, two) = segs(name);
    let low = l.to_ascii_lowercase();
    matches!(low.as_str(), "basename" | "realpath" | "canonicalize" | "escapeshellarg" | "escapeshellcmd" | "shlex" | "shell_escape" | "quote" | "escape" | "sanitize" | "html_escape" | "mysql_real_escape_string" | "pqescapestring" | "sqlite3_mprintf" | "quote_ident" | "htmlspecialchars" | "pathescape" | "queryescape" | "clean" | "base" | "filename" | "file_name" | "secure_filename" | "validate" | "is_valid")
        || low.starts_with("sanitize")
        || low.starts_with("escape")
        || low.starts_with("validate")
        || low.starts_with("shell_quote")
        || matches!(two.as_str(), "filepath::Base" | "path::Base" | "shlex::quote" | "shlex::try_quote" | "shlex::split")
}

/// (kind, argument index) of calls that must not receive text from outside
pub fn sinks(name: &str) -> &'static [(usize, usize)] {
    let (l, two) = segs(name);
    match (l, two.as_str()) {
        ("system", _) | ("popen", _) | ("WinExec", _) | ("ShellExecute", _) | ("shell_exec", _) | ("passthru", _) | ("proc_open", _) => &[(CMD, 0)],
        ("execl", _) | ("execlp", _) | ("execv", _) | ("execvp", _) | ("execve", _) | ("execle", _) => &[(CMD, 0)],
        (_, "os::system") | (_, "os::popen") | (_, "subprocess::getoutput") | (_, "subprocess::getstatusoutput") | (_, "os::execl") | (_, "os::execv") | (_, "os::spawnl") => &[(CMD, 0)],
        (_, "exec::Command") | (_, "exec::CommandContext") | (_, "Command::new") | (_, "child_process::exec") | (_, "child_process::execSync") | (_, "cp::exec") | (_, "Kernel::system") => &[(CMD, 0)],
        ("sqlite3_exec", _) | ("mysql_query", _) | ("mysql_real_query", _) | ("PQexec", _) | ("sqlite3_prepare_v2", _) | ("sqlite3_prepare", _) => &[(SQL, 1)],
        ("Query", _) | ("QueryRow", _) | ("Exec", _) | ("Prepare", _) | ("QueryContext", _) | ("ExecContext", _) | ("execute", _) | ("executemany", _) | ("executescript", _) | ("raw", _) | ("prepare_cached", _) | ("query_row", _) | ("execute_batch", _) | ("query_map", _) | ("prepare", _) => &[(SQL, 0)],
        (_, "sqlx::query") | (_, "sqlx::query_as") | (_, "diesel::sql_query") => &[(SQL, 0)],
        ("fopen", _) | ("open", _) | ("creat", _) | ("unlink", _) | ("remove", _) | ("rmdir", _) | ("opendir", _) | ("chdir", _) | ("access", _) | ("stat", _) | ("lstat", _) | ("readlink", _) | ("mkdir", _) | ("chmod", _) | ("truncate", _) => &[(PATH, 0)],
        ("openat", _) | ("freopen", _) => &[(PATH, 1)],
        ("rename", _) | ("link", _) | ("symlink", _) => &[(PATH, 0), (PATH, 1)],
        (_, "File::open") | (_, "File::create") | (_, "fs::read_to_string") | (_, "fs::read") | (_, "fs::write") | (_, "fs::remove_file") | (_, "fs::remove_dir_all") | (_, "fs::create_dir_all") | (_, "fs::create_dir") | (_, "fs::copy") | (_, "fs::read_dir") | (_, "OpenOptions::open") => &[(PATH, 0)],
        (_, "os::Open") | (_, "os::OpenFile") | (_, "os::ReadFile") | (_, "os::WriteFile") | (_, "ioutil::ReadFile") | (_, "ioutil::WriteFile") | (_, "os::Remove") | (_, "os::RemoveAll") | (_, "os::Create") | (_, "os::Mkdir") | (_, "os::MkdirAll") | (_, "os::ReadDir") | (_, "http::ServeFile") => &[(PATH, 0)],
        (_, "builtins::open") | (_, "os::remove") | (_, "os::unlink") | (_, "shutil::rmtree") | (_, "fs::readFile") | (_, "fs::readFileSync") | (_, "fs::writeFileSync") | (_, "fs::unlink") | (_, "fs::createReadStream") => &[(PATH, 0)],
        ("printf", _) | ("vprintf", _) | ("syslog", _) => &[(FMT, 0)],
        ("fprintf", _) | ("dprintf", _) | ("vfprintf", _) | ("sprintf", _) | ("vsprintf", _) => &[(FMT, 1)],
        ("snprintf", _) | ("vsnprintf", _) => &[(FMT, 2)],
        (_, "fmt::Printf") | (_, "fmt::Sprintf") | (_, "fmt::Errorf") | (_, "log::Printf") | (_, "log::Fatalf") | (_, "log::Panicf") => &[(FMT, 0)],
        (_, "fmt::Fprintf") => &[(FMT, 1)],
        ("eval", _) | ("exec", _) | ("execfile", _) | ("compile", _) | ("assert", _) | ("create_function", _) | ("Function", _) | ("setTimeout_str", _) => &[(EVAL, 0)],
        (_, "vm::runInNewContext") | (_, "vm::runInContext") | (_, "template::HTML") | (_, "template::JS") => &[(EVAL, 0)],
        _ => &[],
    }
}

/// functions whose argument is a size that must not come unchecked from outside: (argument, size multiplies another)
pub fn size_args(name: &str) -> &'static [usize] {
    let (l, _) = segs(name);
    match l {
        "malloc" | "alloca" | "g_malloc" | "xmalloc" | "valloc" | "kmalloc" => &[0],
        "calloc" => &[0, 1],
        "realloc" => &[1],
        "with_capacity" | "reserve" => &[0],
        "from_raw_parts" | "from_raw_parts_mut" => &[1],
        _ => &[],
    }
}

/// arguments that are lengths in bytes: they must not be negative or wrapped
pub fn len_args(name: &str) -> &'static [usize] {
    let (l, _) = segs(name);
    match l {
        "memcpy" | "memmove" | "memset" | "strncpy" | "strncat" | "read" | "recv" | "write" | "send" | "pread" => &[2],
        "fgets" | "snprintf" | "strndup" => &[1],
        "fread" | "fwrite" => &[1, 2],
        _ => &[],
    }
}

/// result type and range of well known functions
pub fn ret_range(name: &str) -> Option<(Ty, Iv)> {
    let (l, _) = segs(name);
    Some(match l {
        "strlen" | "wcslen" | "strnlen" => (Ty::int(64, false), Iv::new(0, (1 << 62) - 1)),
        "len" | "size" | "count" | "capacity" | "length" => (Ty::int(64, false), Iv::new(0, (1 << 62) - 1)),
        "rand" => (Ty::int(32, true), Iv::new(0, i32::MAX as i128)),
        "random" => (Ty::int(64, true), Iv::new(0, i32::MAX as i128)),
        "getchar" | "fgetc" | "getc" => (Ty::int(32, true), Iv::new(-1, 255)),
        "abs" => (Ty::int(32, true), Iv::new(0, i32::MAX as i128 + 1)),
        _ => return None,
    })
}

/// pointer arguments the callee only reads or writes through: it does not keep, free or return them
pub fn nonescape(name: &str) -> bool {
    let (l, _) = segs(name);
    matches!(
        l,
        "memcpy" | "memmove" | "memset" | "memcmp" | "strcpy" | "strncpy" | "strcat" | "strncat" | "strlen" | "strcmp" | "strncmp" | "strchr" | "strrchr" | "strstr" | "printf" | "fprintf" | "sprintf" | "snprintf" | "puts" | "fputs" | "fwrite" | "fread" | "fgets" | "fclose" | "fflush" | "write" | "read" | "send" | "recv" | "atoi" | "atol" | "strtol" | "strtoul" | "perror" | "scanf" | "fscanf" | "sscanf" | "fputc" | "putc" | "memchr" | "strncasecmp" | "strcasecmp" | "isalpha" | "isdigit" | "toupper" | "tolower" | "assert" | "len" | "println" | "print" | "format" | "eprintln" | "to_string" | "as_ptr" | "is_null" | "close" | "unlink" | "open" | "stat" | "access" | "getenv" | "system" | "strdup" | "syslog" | "gets" | "puts_s" | "fseek" | "ftell" | "rewind" | "feof" | "ferror" | "free" | "delete"
    )
}
