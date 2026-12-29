//! What "allow safe actions" lets through. Only what is recognized passes. Everything else asks.
use crate::policy::{Permission, could_show_env, is_secret_name, person_home, resolve, searched};
use objc2_foundation::NSString;
use serde_json::Value;
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

/// How much a safe action does. None instead of a level means: ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Changes nothing.
    Read,
    /// Adds, copies or moves something, and loses nothing.
    Change,
    /// Changes a file in the chat's folder. Only safe while undo works.
    Edit,
}

/// `input` is what the model passed to the tool.
pub fn judge(dir: &Path, p: &Permission, input: Option<&Value>) -> Option<Level> {
    Judge { home: person_home()?, dir: resolve(dir, "")? }.request(p, input)
}

struct Judge {
    home: PathBuf,
    dir: PathBuf,
}

/// For comparing: Mac disks treat upper and lower case, and both ways to write é, as the same.
fn fold(path: &Path) -> Option<PathBuf> {
    let text = path.to_str()?;
    let text = if text.is_ascii() { text.to_string() } else { NSString::from_str(text).precomposedStringWithCanonicalMapping().to_string() };
    Some(text.to_lowercase().into())
}

fn under(path: &Path, parent: &Path) -> bool {
    fold(path).zip(fold(parent)).is_some_and(|(path, parent)| path.starts_with(parent))
}

fn exists(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

fn hidden(part: Component) -> bool {
    part.as_os_str().as_encoded_bytes().starts_with(b".")
}

impl Judge {
    fn request(&self, p: &Permission, input: Option<&Value>) -> Option<Level> {
        match p.action.as_str() {
            // The engine asks again for the action itself.
            "external_directory" => Some(Level::Read),
            "read" => (!p.resources.is_empty() && p.resources.iter().all(|r| self.readable(&self.dir, r))).then_some(Level::Read),
            "grep" => {
                let place = searched(p)?;
                let include = p.metadata.get("include").and_then(Value::as_str);
                self.searchable(&self.dir, place, include).then_some(Level::Read)
            }
            "glob" => {
                let climbs = |r: &String| r.starts_with('/') || r.split('/').any(|part| part == "..");
                (!p.resources.iter().any(climbs) && self.listable(&self.dir, searched(p)?)).then_some(Level::Read)
            }
            "websearch" => Some(Level::Read),
            "webfetch" => (!p.resources.is_empty() && p.resources.iter().all(|url| public(url))).then_some(Level::Read),
            "edit" => self.edit(p, input),
            "shell" => {
                let text = |key| input.and_then(|i| i.get(key));
                let place = match text("workdir") {
                    None | Some(Value::Null) => self.dir.clone(),
                    Some(folder) => self.dir.join(folder.as_str()?),
                };
                self.command(text("command")?.as_str()?, &place)
            }
            _ => None,
        }
    }

    fn edit(&self, p: &Permission, input: Option<&Value>) -> Option<Level> {
        let listed = p.metadata.get("files")?.as_array().filter(|l| !l.is_empty())?;
        let mut paths: Vec<&str> = p.resources.iter().map(String::as_str).collect();
        for file in listed {
            paths.push(file.get("file")?.as_str()?);
            // Nothing is left of the file.
            if file.get("patch")?.as_str()?.contains(" +0,0 @@") || !matches!(file.get("status")?.as_str()?, "added" | "modified") {
                return None;
            }
        }
        let mut level = Level::Change;
        for path in paths {
            let real = self.writable(&self.dir, path)?;
            if exists(&real) {
                if !real.is_file() {
                    return None;
                }
                if self.needs_undo(&real) {
                    level = Level::Edit;
                } else {
                    // Undo does not reach it, so only a part of it may change.
                    input?.get("oldString")?;
                }
            }
        }
        Some(level)
    }

    /* ---- places ---- */

    /// The chat works in a normal folder, and this is in it.
    fn in_folder(&self, real: &Path) -> bool {
        !under(&self.home, &self.dir) && under(real, &self.dir)
    }

    /// In a chat for the whole Mac, undo never works, so every change to a file asks.
    fn needs_undo(&self, real: &Path) -> bool {
        under(real, &self.dir) || under(&self.home, &self.dir)
    }

    /// Passwords, app data and parts of the system.
    fn private(&self, real: &Path) -> bool {
        if self.in_folder(real) {
            return false;
        }
        let (Some(real), Some(home), Some(dir)) = (fold(real), fold(&self.home), fold(&self.dir)) else { return true };
        if let Ok(rest) = real.strip_prefix(&home) {
            let mut parts = rest.components();
            let first = parts.clone().next();
            return first.is_some_and(|c| hidden(c) || c.as_os_str() == "library") || (!real.starts_with(&dir) && parts.any(hidden));
        }
        if real.starts_with("/private/var/folders") {
            return false;
        }
        let closed = ["/library", "/private/etc", "/private/var", "/dev", "/system/volumes", "/network"];
        closed.iter().any(|c| real.starts_with(c)) || real.components().nth(1).is_some_and(hidden) || (real.starts_with("/users/") && !real.starts_with("/users/shared"))
    }

    /// Something private is somewhere below it.
    fn holds_private(&self, real: &Path) -> bool {
        [self.home.as_path(), Path::new("/private/etc"), Path::new("/Library")].iter().any(|p| under(p, real))
    }

    fn secret(&self, typed: &str, real: &Path) -> bool {
        [Path::new(typed), real].iter().any(|p| p.file_name().is_some_and(|n| is_secret_name(&n.to_string_lossy()))) || self.private(real)
    }

    fn listable(&self, at: &Path, path: &str) -> bool {
        !path.is_empty() && resolve(at, path).is_some_and(|real| !self.private(&real))
    }

    fn readable(&self, at: &Path, path: &str) -> bool {
        !path.is_empty() && resolve(at, path).is_some_and(|real| !self.secret(path, &real))
    }

    /// Whether every file below it may be read.
    fn searchable(&self, at: &Path, path: &str, include: Option<&str>) -> bool {
        self.readable(at, path) && resolve(at, path).is_some_and(|real| !self.holds_private(&real) && !could_show_env(&real, include))
    }

    /// The real place, when something may be put there.
    fn writable(&self, at: &Path, path: &str) -> Option<PathBuf> {
        let real = resolve(at, path).filter(|_| !path.is_empty())?;
        // Programs in a bin folder can take the place of commands like ls.
        let runs = real.components().any(|c| [".git", "bin", ".bin", "sbin"].iter().any(|n| c.as_os_str().eq_ignore_ascii_case(n)));
        let known = self.in_folder(&real) || under(&real, &self.home) || is_temporary(&real) || fold(&real)?.strip_prefix("/volumes").is_ok_and(|p| p.components().count() > 1);
        // A command could take a new file with such a name for a flag.
        let like_a_flag = !exists(&real) && real.file_name().is_some_and(|n| n.as_encoded_bytes().starts_with(b"-"));
        (known && !runs && !like_a_flag && !self.secret(path, &real)).then_some(real)
    }

    /* ---- commands ---- */

    fn command(&self, text: &str, workdir: &Path) -> Option<Level> {
        let parts = parse(text)?;
        let at = resolve(workdir, "")?;
        if self.private(&at) {
            return None;
        }
        let mut run = Run { judge: self, plain: at == workdir, logical: at.clone(), at, only_cd: true, chain: 0, either: false, taken: vec![], folders: vec![], made: vec![], reads: vec![], writes: vec![] };
        let mut level = Level::Read;
        for (i, part) in parts.iter().enumerate() {
            level = level.max(run.part(part, parts.get(i + 1).map(|p| p.before))?);
        }
        Some(level)
    }
}

/// True as well when the folder is too large to look through.
fn holds_link(folder: &Path) -> bool {
    let (mut left, mut folders) = (20_000, vec![folder.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder) else { return true };
        for entry in entries {
            left -= 1;
            match entry.and_then(|e| Ok((e.file_type()?, e.path()))) {
                Ok((kind, _)) if kind.is_symlink() || left < 0 => return true,
                Ok((kind, path)) if kind.is_dir() => folders.push(path),
                Ok(_) => {}
                Err(_) => return true,
            }
        }
    }
    false
}

/// Files here disappear by themselves.
fn is_temporary(real: &Path) -> bool {
    fold(real).is_some_and(|p| p.starts_with("/private/tmp") || p.starts_with("/private/var/folders"))
}

/// An address on the internet, not on this Mac or in this network.
fn public(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")) else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.').to_lowercase();
    let last = host.rsplit('.').next().unwrap_or_default();
    host.contains('.')
        && host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && last.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
        && !["local", "localhost", "internal", "lan", "home", "arpa"].contains(&last)
        && !rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())].contains(['@', '\\'])
}

/* ---- reading a command as zsh does ---- */

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Start,
    /// ; or a new line
    Then,
    And,
    Or,
    Pipe,
}

#[derive(Clone, Default)]
struct Word {
    /// Each character, and whether it stands for others.
    chars: Vec<(char, bool)>,
    tilde: bool,
    quoted: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    In,
    Replace,
    Append,
}

struct Part {
    before: Op,
    words: Vec<Word>,
    files: Vec<(Way, Word)>,
}

impl Word {
    fn text(&self) -> String {
        self.chars.iter().map(|c| c.0).collect()
    }
    fn is_wild(&self) -> bool {
        self.chars.iter().any(|c| c.1)
    }
}

/// None for anything that does more than run simple commands: variables, substitutions, loops, background jobs.
fn parse(text: &str) -> Option<Vec<Part>> {
    fn end_word(word: &mut Option<Word>, way: &mut Option<Way>, part: &mut Part) {
        if let Some(word) = word.take() {
            match way.take() {
                Some(way) => part.files.push((way, word)),
                None => part.words.push(word),
            }
        }
    }
    let fresh = |before| Part { before, words: vec![], files: vec![] };
    let c: Vec<char> = text.trim_matches([' ', '\t', '\n']).chars().collect();
    let ends = |i: usize| c.get(i).is_none_or(|c| matches!(c, ' ' | '\t' | '\n' | ';' | '|' | '&' | '<' | '>'));
    let is = |i: usize, s: &str| s.chars().enumerate().all(|(n, want)| c.get(i + n) == Some(&want));
    let (mut parts, mut part) = (vec![], fresh(Op::Start));
    let (mut word, mut way): (Option<Word>, Option<Way>) = (None, None);
    let mut i = 0;
    while i < c.len() {
        let now = c[i];
        i += 1;
        match now {
            ' ' | '\t' => end_word(&mut word, &mut way, &mut part),
            '\n' | ';' | '|' | '&' if !(now == '&' && is(i, ">")) => {
                end_word(&mut word, &mut way, &mut part);
                let double = c.get(i) == Some(&now);
                let op = match (now, double) {
                    ('\n', _) | (';', false) => Op::Then,
                    ('&', true) => Op::And,
                    ('|', true) => Op::Or,
                    ('|', false) if !is(i, "&") => Op::Pipe,
                    _ => return None,
                };
                i += usize::from(matches!(op, Op::And | Op::Or));
                if way.is_some() {
                    return None;
                }
                if part.words.is_empty() {
                    if now == '\n' && part.files.is_empty() {
                        continue; // an empty line
                    }
                    return None;
                }
                parts.push(std::mem::replace(&mut part, fresh(op)));
            }
            '&' => {
                // &>/dev/null
                end_word(&mut word, &mut way, &mut part);
                if way.is_some() || !is(i, ">/dev/null") || !ends(i + 10) {
                    return None;
                }
                i += 10;
            }
            '<' | '>' => {
                let number = word.as_ref().filter(|w| !w.quoted && !w.chars.is_empty() && w.chars.iter().all(|c| c.0.is_ascii_digit())).map(Word::text);
                if number.is_some() {
                    if now == '<' || !matches!(number.as_deref(), Some("1" | "2")) {
                        return None;
                    }
                    word = None;
                }
                end_word(&mut word, &mut way, &mut part);
                if way.is_some() {
                    return None;
                }
                let append = now == '>' && is(i, ">");
                i += usize::from(append);
                if !append && now == '>' && (is(i, "&1") || is(i, "&2")) && ends(i + 2) {
                    i += 2;
                    continue;
                }
                if matches!(c.get(i), None | Some('<' | '>' | '&' | '|' | '!' | '(')) {
                    return None;
                }
                way = Some(if now == '<' { Way::In } else if append { Way::Append } else { Way::Replace });
            }
            '\'' => {
                let w = word.get_or_insert_default();
                w.quoted = true;
                let end = c[i..].iter().position(|c| *c == '\'')?;
                w.chars.extend(c[i..i + end].iter().map(|c| (*c, false)));
                i += end + 1;
            }
            '"' => {
                let w = word.get_or_insert_default();
                w.quoted = true;
                let end = c[i..].iter().position(|c| *c == '"')?;
                if c[i..i + end].iter().any(|c| matches!(c, '$' | '`' | '\\')) {
                    return None;
                }
                w.chars.extend(c[i..i + end].iter().map(|c| (*c, false)));
                i += end + 1;
            }
            '\\' => {
                let next = *c.get(i).filter(|c| !c.is_control())?;
                let w = word.get_or_insert_default();
                w.quoted = true;
                w.chars.push((next, false));
                i += 1;
            }
            '~' if word.is_none() && (ends(i) || is(i, "/")) => word = Some(Word { tilde: true, ..Default::default() }),
            '$' | '`' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '#' | '~' => return None,
            '=' if word.is_none() => return None,
            now if now.is_control() => return None,
            now => word.get_or_insert_default().chars.push((now, matches!(now, '*' | '?'))),
        }
    }
    end_word(&mut word, &mut way, &mut part);
    if way.is_some() || part.words.is_empty() {
        return None;
    }
    parts.push(part);
    Some(parts)
}

/// Upper and lower case count as the same here: rather one file too many than one too few.
fn fits(pattern: &[(char, bool)], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some((('*', true), rest)) => (0..=name.len()).any(|n| fits(rest, &name[n..])),
        Some(((c, wild), rest)) => name.split_first().is_some_and(|(n, left)| (*wild || c.eq_ignore_ascii_case(n)) && fits(rest, left)),
    }
}

/* ---- judging the parts of a command in order ---- */

struct Arg {
    text: String,
    /// It came from a pattern like *.txt.
    wild: bool,
}

struct Run<'a> {
    judge: &'a Judge,
    /// Where the command is, and the same place as the shell writes it.
    at: PathBuf,
    logical: PathBuf,
    plain: bool,
    only_cd: bool,
    /// Parts joined by && have the same number: a later one runs only when the earlier ones worked.
    chain: usize,
    /// After || it is not sure that the part before ran.
    either: bool,
    /// What earlier parts created, moved or moved away.
    taken: Vec<PathBuf>,
    /// Folders that were copied or moved. What is in them is not where it was.
    folders: Vec<PathBuf>,
    /// New folders, with the chain, and whether they are made in any case.
    made: Vec<(PathBuf, usize, bool)>,
    /// Files whose content the current pipe reads, and those it writes.
    reads: Vec<PathBuf>,
    writes: Vec<PathBuf>,
}

enum Uses {
    /// The words are only text.
    Text,
    /// Shows names, sizes and dates.
    Names,
    /// Shows what is in the files.
    Content,
    /// The same, after a pattern.
    Search,
}

struct Tool {
    flags: &'static str,
    /// Flags with a value.
    valued: &'static str,
    long: &'static [&'static str],
    uses: Uses,
}

fn tool(name: &str) -> Option<Tool> {
    let t = |flags, valued, long, uses| Some(Tool { flags, valued, long, uses });
    use Uses::*;
    match name {
        "echo" | "printf" => t("neE", "", &[], Text),
        "true" | "false" | "whoami" | "sw_vers" => t("", "", &[], Text),
        "pwd" => t("LP", "", &[], Text),
        "uname" => t("amnprsv", "", &[], Text),
        "date" => t("u", "v", &[], Text),
        "basename" | "dirname" => t("a", "s", &[], Text),
        "which" => t("a", "", &[], Text),
        "tr" => t("cCds", "", &[], Text),
        "ls" => t("1aAlhtrSsFfGginopqRTuUwxCcdmLHkO@", "", &["color", "color="], Names),
        "du" => t("shkmgacxHL", "d", &[], Names),
        "df" => t("hHkmgPl", "", &[], Names),
        "stat" => t("FLlnqrsx", "ft", &[], Names),
        "file" => t("bhiIL", "", &["mime", "mime-type", "brief"], Names),
        "realpath" | "readlink" => t("f", "", &[], Names),
        "tree" => t("adfshpDCiF", "LIP", &[], Names),
        "cat" => t("benstuv", "", &[], Content),
        "head" => t("q", "nc", &["lines=", "bytes="], Content),
        "tail" => t("qr", "nc", &["lines=", "bytes="], Content),
        "wc" => t("clmwL", "", &[], Content),
        "cut" => t("sn", "bcdf", &[], Content),
        "sort" => t("nrufbdgMhVsi", "kt", &["reverse", "unique"], Content),
        "uniq" => t("cdui", "fs", &[], Content),
        "nl" => t("", "bnsvw", &[], Content),
        "strings" => t("a", "n", &[], Content),
        "diff" => t("uqwbBiNsyr", "U", &["brief", "unified", "side-by-side", "recursive"], Content),
        "cmp" => t("ls", "", &[], Content),
        "md5" => t("qr", "", &[], Content),
        "shasum" => t("b", "a", &[], Content),
        "cksum" | "md5sum" | "sha256sum" => t("", "", &[], Content),
        "grep" | "egrep" | "fgrep" => t(
            "inrlLcvwxohHsqEFGa", "ABCme",
            &["include=", "exclude=", "exclude-dir=", "color", "color=", "ignore-case", "line-number", "recursive", "count", "files-with-matches"],
            Search,
        ),
        "rg" => t("inlcvwoFsSNUu.", "ABCmtTge", &["files", "hidden", "no-heading", "no-ignore", "ignore-case", "line-number", "count", "files-with-matches", "glob=", "type="], Search),
        _ => None,
    }
}

/// None when a flag comes after something else.
fn early(args: Vec<Arg>) -> Option<Vec<Arg>> {
    let first = args.iter().position(|a| !a.text.starts_with('-') || a.text.len() < 2).unwrap_or(args.len());
    (!args[first..].iter().any(|a| a.text.starts_with('-'))).then_some(args)
}

struct Used {
    letters: String,
    long: Vec<String>,
    values: Vec<(char, String)>,
    rest: Vec<Arg>,
}

/// Many Mac programs take everything after the first file as a file, so -n can be one there.
/// Fine when nothing has that name and it is one word.
fn late(flag: &str, flags: &str) -> bool {
    !flags.is_empty() && flag != "--" && (flag.starts_with("--") || flag[1..].chars().all(|c| flags.contains(c)))
}

/// Sorts words into flags and the rest. None when a flag is not in the lists.
fn flags(args: Vec<Arg>, flags: &str, valued: &str, long: &[&str], number: bool, dashes: bool) -> Option<Used> {
    let mut used = Used { letters: String::new(), long: vec![], values: vec![], rest: vec![] };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg.text.len() < 2 || !arg.text.starts_with('-') {
            used.rest.push(arg);
        } else if arg.wild || (!dashes && !used.rest.is_empty() && !late(&arg.text, flags)) {
            return None;
        } else if arg.text == "--" {
            if !dashes {
                return None;
            }
            used.rest.extend(args.by_ref());
            if used.rest.iter().any(|a| a.text.starts_with('-')) {
                return None;
            }
        } else if let Some(name) = arg.text.strip_prefix("--") {
            let known = name.find('=').map_or(name, |at| &name[..=at]);
            if !long.contains(&known) {
                return None;
            }
            used.long.push(name.into());
        } else if number && arg.text[1..].bytes().all(|b| b.is_ascii_digit()) {
        } else {
            for (at, c) in arg.text[1..].char_indices() {
                if valued.contains(c) {
                    let left = &arg.text[1 + at + c.len_utf8()..];
                    let value = if left.is_empty() { args.next().filter(|a| !a.wild)?.text } else { left.into() };
                    used.values.push((c, value));
                    break;
                }
                if !flags.contains(c) {
                    return None;
                }
                used.letters.push(c);
            }
        }
    }
    Some(used)
}

impl Run<'_> {
    fn part(&mut self, part: &Part, next: Option<Op>) -> Option<Level> {
        self.either = part.before == Op::Or || (self.either && part.before != Op::Then);
        if part.before != Op::And || self.either {
            self.chain += 1;
        }
        let piped = part.before == Op::Pipe || next == Some(Op::Pipe);
        if part.before != Op::Pipe {
            (self.reads, self.writes) = (vec![], vec![]);
        }
        let certain = matches!(part.before, Op::Start | Op::Then);
        let mut level = Level::Read;
        let mut args = vec![];
        for word in &part.words {
            args.extend(self.expand(word)?);
        }
        if args.first()?.wild {
            return None;
        }
        let name = args.remove(0).text;
        if name == "cd" {
            return (self.only_cd && part.before != Op::Pipe && part.files.is_empty() && !matches!(next, Some(Op::Pipe | Op::Or))).then(|| self.cd(&args))?;
        }
        self.only_cd = false;
        let done = match name.as_str() {
            // Both sides of a pipe run at the same time, so their order is not known.
            "mkdir" | "touch" | "cp" | "mv" if piped => None,
            "mkdir" => self.mkdir(args, certain),
            "touch" => self.touch(args),
            "cp" | "mv" => self.copy(args, name == "mv"),
            "find" => self.find(args),
            "mdfind" => self.mdfind(args),
            "sed" => self.sed(args),
            "git" => self.git(args),
            _ => self.look(&name, args),
        }?;
        level = level.max(done);
        for (way, word) in &part.files {
            level = level.max(self.redirect(*way, word)?);
        }
        if piped {
            // The other side may have made a file before a pattern is filled in.
            for word in part.words.iter().filter(|w| w.is_wild()) {
                let path = self.path(word);
                self.reads.push(resolve(&self.at, path.rsplit_once('/').map_or(".", |(folder, _)| folder))?);
            }
        }
        // A file that feeds itself grows until the disk is full.
        let feeds_itself = self.writes.iter().any(|to| self.reads.iter().any(|from| under(to, from)));
        (!feeds_itself).then_some(level)
    }

    fn path(&self, word: &Word) -> String {
        if word.tilde { format!("{}{}", self.judge.home.display(), word.text()) } else { word.text() }
    }

    fn expand(&self, word: &Word) -> Option<Vec<Arg>> {
        if !word.is_wild() {
            return Some(vec![Arg { text: self.path(word), wild: false }]);
        }
        let cut = word.chars.iter().rposition(|c| c.0 == '/').map_or(0, |at| at + 1);
        let (head, pattern) = word.chars.split_at(cut);
        if head.iter().any(|c| c.1) || !pattern.iter().all(|c| c.0.is_ascii()) {
            return None;
        }
        let head = self.path(&Word { chars: head.to_vec(), ..word.clone() });
        let folder = resolve(&self.at, &head)?;
        // An earlier part may have put something there.
        if self.taken.iter().any(|t| under(t, &folder)) || self.judge.private(&folder) {
            return None;
        }
        let mut found = vec![];
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let letters: Vec<char> = name.chars().collect();
            if (!name.starts_with('.') || pattern[0].0 == '.') && (!name.is_ascii() || fits(pattern, &letters)) {
                if head.is_empty() && name.starts_with('-') || found.len() >= 2000 {
                    return None;
                }
                found.push(Arg { text: format!("{head}{name}"), wild: true });
            }
        }
        if found.is_empty() {
            found.push(Arg { text: head + &pattern.iter().map(|c| c.0).collect::<String>(), wild: true });
        }
        Some(found)
    }

    /// An earlier part of the command already did something with it.
    fn is_taken(&self, real: &Path) -> bool {
        self.taken.iter().any(|t| under(t, real) || under(real, t))
    }

    fn was_moved(&self, path: &str) -> bool {
        resolve(&self.at, path).is_none_or(|real| self.folders.iter().any(|f| under(&real, f) || under(f, &real)))
    }

    fn is_dir(&self, real: &Path) -> bool {
        real.is_dir() || self.made.iter().any(|(path, chain, certain)| path == real && (*certain || *chain == self.chain))
    }

    fn cd(&mut self, args: &[Arg]) -> Option<Level> {
        let [Arg { text, wild: false }] = args else { return None };
        if text.is_empty() || text.starts_with('-') || !self.plain {
            return None;
        }
        // The shell goes up from the path as written, everything else from the real place.
        let mut logical = PathBuf::new();
        for part in self.logical.join(text).components() {
            match part {
                Component::ParentDir => drop(logical.pop()),
                Component::CurDir => {}
                part => logical.push(part),
            }
        }
        let real = resolve(&self.at, text)?;
        if resolve(&logical, "")? != real || self.judge.private(&real) || fs::read_dir(&real).is_err() {
            return None;
        }
        (self.at, self.logical) = (real, logical);
        Some(Level::Read)
    }

    fn redirect(&mut self, way: Way, word: &Word) -> Option<Level> {
        let path = self.path(word);
        if word.is_wild() {
            return None;
        }
        if way == Way::In {
            self.reads.push(resolve(&self.at, &path)?);
            return (self.judge.readable(&self.at, &path) && !self.was_moved(&path)).then_some(Level::Read);
        }
        if path == "/dev/null" {
            return Some(Level::Read);
        }
        let real = self.judge.writable(&self.at, &path)?;
        self.writes.push(real.clone());
        if self.taken.contains(&real) && way == Way::Append && !exists(&real) && self.folders.is_empty() {
            return Some(Level::Change); // more text for a file this command made
        }
        if self.is_taken(&real) {
            return None;
        }
        if exists(&real) {
            if way == Way::Replace || !real.is_file() {
                return None;
            }
            return Some(if self.judge.needs_undo(&real) { Level::Edit } else { Level::Change });
        }
        self.taken.push(real);
        Some(Level::Change)
    }

    fn mkdir(&mut self, args: Vec<Arg>, certain: bool) -> Option<Level> {
        let used = flags(early(args)?, "pv", "", &[], false, false)?;
        for arg in used.rest {
            let real = self.judge.writable(&self.at, &arg.text)?;
            if self.is_taken(&real) || exists(&real) && !real.is_dir() {
                return None;
            }
            for folder in real.ancestors().take_while(|f| !exists(f)) {
                self.made.push((folder.into(), self.chain, certain));
            }
        }
        Some(Level::Change)
    }

    fn touch(&mut self, args: Vec<Arg>) -> Option<Level> {
        for arg in flags(early(args)?, "", "", &[], false, false)?.rest {
            let real = self.judge.writable(&self.at, &arg.text)?;
            if self.is_taken(&real) {
                return None;
            }
            self.taken.push(real);
        }
        Some(Level::Change)
    }

    fn copy(&mut self, args: Vec<Arg>, moves: bool) -> Option<Level> {
        let used = flags(early(args)?, if moves { "nv" } else { "Rrapnvc" }, "", &[], false, false)?;
        let deep = used.letters.contains(['R', 'r', 'a']);
        let mut from = used.rest;
        let to = from.pop().filter(|to| !to.wild && !from.is_empty())?;
        let plain_end = |path: &str| !matches!(path.rsplit('/').next(), Some("." | ".."));
        let place = resolve(&self.at, &to.text)?;
        let into = self.is_dir(&place);
        if !into && (from.len() > 1 || to.text.ends_with('/') || !plain_end(&to.text)) {
            return None;
        }
        for source in from {
            let typed = self.at.join(source.text.trim_end_matches('/'));
            let kind = typed.symlink_metadata().ok()?.file_type();
            let real = resolve(&self.at, &source.text)?;
            if kind.is_symlink() || !plain_end(&source.text) || !(kind.is_file() || kind.is_dir()) || self.is_taken(&real) || !self.judge.readable(&self.at, &source.text) {
                return None;
            }
            // With / at the end, cp takes what is in the folder instead of the folder.
            if kind.is_dir() && (self.judge.holds_private(&real) || !moves && (!deep || source.text.ends_with('/'))) {
                return None;
            }
            // With -R, cp follows links, so a private file could get a harmless name.
            if kind.is_dir() && !moves && !used.letters.contains('a') && holds_link(&real) {
                return None;
            }
            if moves {
                self.judge.writable(&self.at, &source.text)?;
                let usual = ["applications", "desktop", "documents", "downloads", "movies", "music", "pictures", "public"];
                let is_usual = real.parent() == Some(&self.judge.home) && usual.iter().any(|u| real.file_name().is_some_and(|n| n.eq_ignore_ascii_case(u)));
                // The place this command runs in, or the chat's own folder.
                if is_usual || under(&self.at, &real) || under(&self.judge.dir, &real) {
                    return None;
                }
            }
            let target = if into {
                place.join(real.file_name()?)
            } else {
                let typed = self.at.join(&to.text);
                let parent = resolve(typed.parent()?, "")?;
                if !self.is_dir(&parent) {
                    return None;
                }
                parent.join(typed.file_name()?)
            };
            if exists(&target) {
                return None;
            }
            let target = self.judge.writable(Path::new("/"), target.to_str()?)?;
            if self.is_taken(&target) || self.is_dir(&target) || under(&target, &real) {
                return None;
            }
            if moves && is_temporary(&target) && !self.judge.in_folder(&target) && !under(&target, &self.judge.home) {
                return None;
            }
            if kind.is_dir() {
                self.folders.push(target.clone());
                self.folders.extend(moves.then(|| real.clone()));
            }
            self.taken.push(target);
            self.taken.extend(moves.then_some(real));
        }
        Some(Level::Change)
    }

    fn look(&mut self, name: &str, args: Vec<Arg>) -> Option<Level> {
        let tool = tool(name)?;
        if matches!(name, "echo" | "printf") {
            return (name == "echo" || !args.first()?.text.starts_with('-')).then_some(Level::Read);
        }
        if args.iter().any(|a| a.text.starts_with('-') && a.text.len() > 1 && exists(&self.at.join(&a.text))) {
            return None;
        }
        let used = flags(args, tool.flags, tool.valued, tool.long, matches!(name, "head" | "tail" | "grep"), false)?;
        let mut rest = used.rest;
        match tool.uses {
            Uses::Text => (name != "date" || rest.iter().all(|a| a.text.starts_with('+'))).then_some(Level::Read),
            Uses::Names => rest.iter().all(|a| self.judge.listable(&self.at, &a.text)).then_some(Level::Read),
            Uses::Content | Uses::Search => {
                let has_pattern = used.values.iter().any(|v| v.0 == 'e') || used.long.iter().any(|l| l == "files");
                if matches!(tool.uses, Uses::Search) && !has_pattern {
                    if rest.first()?.wild {
                        return None;
                    }
                    rest.remove(0);
                }
                if name == "uniq" && rest.len() > 1 {
                    return None; // the second one is written to
                }
                let deep = name == "rg" || matches!(name, "grep" | "egrep" | "fgrep" | "diff") && (used.letters.contains('r') || used.long.iter().any(|l| l == "recursive"));
                if deep && rest.is_empty() {
                    rest.push(Arg { text: ".".into(), wild: false });
                }
                // Unlike grep, diff goes into linked folders.
                if name == "diff" && deep && !rest.iter().all(|a| resolve(&self.at, &a.text).is_some_and(|real| !holds_link(&real))) {
                    return None;
                }
                let fine = |a: &Arg| {
                    !self.was_moved(&a.text) && if deep { self.judge.searchable(&self.at, &a.text, None) } else { self.judge.readable(&self.at, &a.text) }
                };
                if !rest.iter().all(fine) {
                    return None;
                }
                for arg in rest {
                    self.reads.push(resolve(&self.at, &arg.text)?);
                }
                Some(Level::Read)
            }
        }
    }

    fn sed(&mut self, args: Vec<Arg>) -> Option<Level> {
        // Only: sed -n '5,20p' file
        let [flag, script, files @ ..] = args.as_slice() else { return None };
        let lines = script.text.strip_suffix('p')?;
        let number = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let fine = lines.split_once(',').map_or(number(lines), |(a, b)| number(a) && (number(b) || b == "$"));
        let read = |a: &Arg| !a.text.starts_with('-') && self.judge.readable(&self.at, &a.text) && !self.was_moved(&a.text);
        let done = (flag.text == "-n" && fine && !script.wild && files.iter().all(read)).then_some(Level::Read);
        for file in files {
            self.reads.push(resolve(&self.at, &file.text)?);
        }
        done
    }

    fn find(&mut self, args: Vec<Arg>) -> Option<Level> {
        let mut args = args.into_iter().peekable();
        while let Some(root) = args.next_if(|a| !a.text.starts_with(['-', '!', '('])) {
            if !self.judge.listable(&self.at, &root.text) {
                return None;
            }
        }
        while let Some(arg) = args.next() {
            match arg.text.as_str() {
                _ if arg.wild => return None,
                "!" | "(" | ")" | "-not" | "-o" | "-or" | "-a" | "-and" | "-print" | "-print0" | "-prune" | "-empty" | "-ls" | "-xdev" | "-mount" | "-depth" => {}
                "-name" | "-iname" | "-path" | "-ipath" | "-wholename" | "-regex" | "-iregex" | "-type" | "-maxdepth" | "-mindepth" | "-size" | "-mtime"
                | "-mmin" | "-atime" | "-ctime" | "-newer" | "-perm" | "-user" => drop(args.next().filter(|a| !a.wild)?),
                _ => return None,
            }
        }
        Some(Level::Read)
    }

    fn mdfind(&mut self, args: Vec<Arg>) -> Option<Level> {
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.text.as_str() {
                _ if arg.wild => return None,
                "-0" | "-count" | "-literal" | "-interpret" => {}
                "-name" => drop(args.next().filter(|a| !a.wild)?),
                "-onlyin" => drop(args.next().filter(|a| !a.wild && self.judge.listable(&self.at, &a.text))?),
                other if other.starts_with('-') => return None,
                _ => {}
            }
        }
        Some(Level::Read)
    }

    /* ---- git ---- */

    /// The repository, when nothing in it can make git run a program.
    fn repository(&self, commits: bool) -> Option<PathBuf> {
        for folder in self.at.ancestors() {
            let git = folder.join(".git");
            if exists(&git) {
                if !git.symlink_metadata().ok()?.is_dir() || exists(&git.join("commondir")) || self.judge.private(folder) {
                    return None;
                }
                if !plain_settings(&fs::read_to_string(git.join("config")).ok()?) {
                    return None;
                }
                for hook in fs::read_dir(git.join("hooks")).into_iter().flatten() {
                    let name = hook.ok()?.file_name().to_string_lossy().to_lowercase();
                    if !name.ends_with(".sample") && (commits || name == "post-index-change") {
                        return None;
                    }
                }
                let own = [".gitconfig", ".config/git/config"].map(|f| fs::read_to_string(self.judge.home.join(f)).unwrap_or_default().to_lowercase());
                if commits && own.iter().any(|s| s.contains("hookspath")) {
                    return None;
                }
                // Another repository in this one has settings of its own. 0160000 marks one.
                let files = tracked(&git)?;
                return (!files.iter().any(|(mode, _)| *mode == 0o160000)).then(|| folder.into());
            }
            // A folder can be a repository without .git in it.
            if exists(&folder.join("HEAD")) && exists(&folder.join("objects")) {
                return None;
            }
        }
        None
    }

    fn git(&mut self, args: Vec<Arg>) -> Option<Level> {
        let mut args: Vec<Arg> = args.into_iter().skip_while(|a| a.text == "--no-pager").collect();
        if args.first()?.wild {
            return None;
        }
        let action = args.remove(0).text;
        let root = self.repository(action == "commit")?;
        let show: &[&str] = &[
            "oneline", "stat", "shortstat", "numstat", "graph", "all", "decorate", "decorate=", "no-color", "name-only", "name-status", "cached", "staged", "patch", "no-patch",
            "since=", "until=", "after=", "before=", "author=", "grep=", "format=", "pretty", "pretty=", "abbrev-commit", "date=", "no-merges", "merges", "reverse", "follow",
            "summary", "max-count=",
        ];
        let paths_fine = |rest: &[Arg]| rest.iter().all(|a| a.text.split(':').all(|path| self.judge.readable(&self.at, if path.is_empty() { "." } else { path })));
        match action.as_str() {
            "status" => flags(args, "sbvz", "", &["short", "branch", "porcelain", "porcelain=", "untracked-files=", "ignored", "verbose"], false, true).map(|_| Level::Read),
            "log" | "diff" | "show" => {
                let used = flags(args, "pwbs", "nU", show, true, true)?;
                let content = action != "log" || used.letters.contains('p') || used.long.iter().any(|l| l == "patch");
                // git compares places outside the repository like diff does.
                let leaves = used.rest.iter().any(|a| resolve(&self.at, &a.text).is_none_or(|real| exists(&real) && !under(&real, &root)));
                let shows_secret = || tracked(&root.join(".git")).is_none_or(|files| files.iter().any(|(_, name)| is_secret_name(name)));
                (paths_fine(&used.rest) && !leaves && (!content || !shows_secret())).then_some(Level::Read)
            }
            "branch" => flags(args, "avr", "", &["show-current", "list", "all"], false, false).filter(|u| u.rest.is_empty()).map(|_| Level::Read),
            "remote" => flags(args, "v", "", &[], false, false).filter(|u| u.rest.is_empty()).map(|_| Level::Read),
            "ls-files" => flags(args, "", "", &[], false, true).map(|_| Level::Read),
            "rev-parse" => flags(args, "", "", &["show-toplevel", "abbrev-ref", "short", "is-inside-work-tree"], false, false).map(|_| Level::Read),
            "add" => {
                let used = flags(args, "Auv", "", &["all", "update", "verbose"], false, true)?;
                (paths_fine(&used.rest) && !used.rest.iter().any(|a| a.text.starts_with(':'))).then_some(Level::Change)
            }
            "commit" => {
                let used = flags(args, "aqv", "m", &["message=", "all", "quiet", "verbose"], false, true)?;
                let has_message = !used.values.is_empty() || used.long.iter().any(|l| l.starts_with("message="));
                (has_message && paths_fine(&used.rest)).then_some(Level::Change)
            }
            _ => None,
        }
    }
}

/// Mode and name of every file git keeps here. None when the list cannot be read.
fn tracked(git: &Path) -> Option<Vec<(u32, String)>> {
    let list = match fs::read(git.join("index")) {
        Ok(list) => list,
        Err(e) => return (e.kind() == std::io::ErrorKind::NotFound).then(Vec::new), // nothing was added yet
    };
    let number = |at: usize| Some(u32::from_be_bytes(list.get(at..at + 4)?.try_into().ok()?));
    if !list.starts_with(b"DIRC") || !matches!(number(4)?, 2 | 3) {
        return None;
    }
    let (mut files, mut at) = (vec![], 12);
    for _ in 0..number(8)? {
        let longer = list.get(at + 60)? & 0x40 != 0;
        let start = at + if longer { 64 } else { 62 };
        let length = list.get(start..)?.iter().position(|b| *b == 0)?;
        let path = String::from_utf8_lossy(&list[start..start + length]).into_owned();
        files.push((number(at + 24)?, path.rsplit('/').next()?.to_string()));
        // Each entry ends with 1 to 8 zeros, at a multiple of 8.
        at += (start - at + length + 8) & !7;
    }
    Some(files)
}

/// Only settings that cannot name a program.
fn plain_settings(config: &str) -> bool {
    let mut section = String::new();
    for line in config.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with(['#', ';'])) {
        if let Some(rest) = line.strip_prefix('[') {
            let Some(name) = rest.strip_suffix(']') else { return false };
            let (kind, sub) = name.split_once(' ').unwrap_or((name, "\"\""));
            if !kind.bytes().all(|b| b.is_ascii_alphanumeric()) || !(sub.len() >= 2 && sub.starts_with('"') && sub.ends_with('"')) || sub.contains(']') {
                return false;
            }
            section = kind.to_lowercase();
            continue;
        }
        let key = line.split('=').next().unwrap_or_default().trim().to_lowercase();
        let known: &[&str] = match section.as_str() {
            "core" => &["repositoryformatversion", "filemode", "bare", "logallrefupdates", "ignorecase", "precomposeunicode", "symlinks", "autocrlf"],
            "remote" => &["url", "fetch", "pushurl"],
            "branch" => &["remote", "merge", "rebase", "vscode-merge-base", "description"],
            "user" => &["name", "email"],
            "init" => &["defaultbranch"],
            "pull" => &["rebase", "ff"],
            _ => &[],
        };
        if !known.contains(&key.as_str()) || line.ends_with('\\') {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{collections::BTreeSet, os::unix::fs::symlink, process::Command};

    struct World {
        _temp: tempfile::TempDir,
        judge: Judge,
    }

    /// A home folder with a project in it.
    fn world() -> World {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().canonicalize().unwrap().join("home");
        let dir = home.join("code/site");
        for d in ["code/site/src", "code/site/empty", "Documents/taxes", ".ssh", "Library/Keychains", "Desktop"] {
            fs::create_dir_all(home.join(d)).unwrap();
        }
        for f in ["a.txt", "b.txt", "é.txt", "src/a.txt", "src/c.txt", ".env", "server.pem"] {
            fs::write(dir.join(f), format!("site {f}")).unwrap();
        }
        for f in ["Documents/a.txt", "Documents/letter.txt", "Documents/passwords.txt", "Documents/taxes/2025.pdf", ".ssh/id_ed25519", ".zshrc", "Library/x"] {
            fs::write(home.join(f), format!("home {f}")).unwrap();
        }
        symlink("../../.ssh", dir.join("keys")).unwrap();
        symlink("../../../.zshrc", dir.join("src/rc")).unwrap();
        World { _temp: temp, judge: Judge { home, dir } }
    }

    impl World {
        fn run(&self, command: &str) -> Option<Level> {
            self.judge.command(command, &self.judge.dir)
        }
        fn whole(self) -> World {
            World { judge: Judge { dir: self.judge.home.clone(), home: self.judge.home }, _temp: self._temp }
        }
        fn repository(self) -> World {
            for args in [&["init", "-q"][..], &["config", "user.name", "x"], &["config", "user.email", "x@example.com"]] {
                assert!(Command::new("git").args(args).current_dir(&self.judge.dir).status().unwrap().success());
            }
            self
        }
        fn all(&self, level: Option<Level>, commands: &[&str]) {
            for c in commands {
                assert_eq!(self.run(c), level, "{c}");
            }
        }
    }

    #[test]
    fn looking_is_safe() {
        world().all(Some(Level::Read), &[
            "ls", "ls -la src", "grep -rn site src/a.txt --include='*.txt'", "pwd; whoami", "cat a.txt", "cat src/*.txt | head -5", "head -n 3 a.txt b.txt", "tail -n +2 a.txt",
            "find . -name '*.txt' -maxdepth 2", "find ~ -iname \"*abc*.bin\" 2>/dev/null | head -100", "find . \\( -name a -o -name b \\) -print",
            "mdfind -name '.bin' 2>/dev/null | grep -i abc; echo \"---\"; mdfind \"kMDItemFSName == '*.bin'\" 2>/dev/null | head -50",
            "wc -l < a.txt", "sort a.txt | uniq -c", "grep -n site a.txt b.txt", "sed -n '1,5p' a.txt", "du -sh ~/Documents/*", "date +%Y",
            "cd src && cat a.txt", "cd src; ls", "cd src && cd .. && cat a.txt", "ls ~/Documents", "cat ~/Documents/letter.txt", "ls ../..", "ls src 2>&1 | wc -l",
            "cat a.txt &>/dev/null", "stat -f %z a.txt", "ls\nls src", "ls &&\n  pwd", "file ~/Documents/taxes/2025.pdf", "ls -la ~",
        ]);
    }

    #[test]
    fn private_files_are_not_shown() {
        world().all(None, &[
            "cat .env", "cat server.pem", "cat *", "cat keys/id_ed25519", "cat ~/.ssh/id_ed25519", "cat src/rc", "cat ~/.zshrc", "ls ~/.ssh", "ls ~/.ssh/*", "ls keys",
            "cat ~/Documents/passwords.txt", "grep -r site .", "grep -rn KEY ~", "rg KEY", "cat < .env", "cat ../../.zshrc", "cd ~/.ssh && ls", "cd keys && ls", "head ~/Library/x",
            "cat .E*", "cat ~/LIBRARY/x", "cat /etc/passwd", "cat /.vol/1/2", "cat /System/Volumes/Data/Users/x/.zshrc", "diff .env a.txt", "tail -n 1 -- .env", "cat /dev/zero",
        ]);
    }

    #[test]
    fn making_copying_and_moving_is_safe() {
        world().all(Some(Level::Change), &[
            "mkdir new", "mkdir -p deep/er && touch deep/er/x", "touch new.txt", "echo hi > new.txt", "echo a > new.txt && echo b >> new.txt", "cat a.txt b.txt > both.txt",
            "cp a.txt copy.txt", "cp a.txt empty/", "cp -a src src2", "mv a.txt c.txt", "mv a.txt b.txt empty", "mkdir -p text && mv *a.txt b.txt text/", "mv src empty/",
            "mv ~/Documents/letter.txt ~/Desktop/", "mv a.txt ~/Documents/site.txt", "cp a.txt /tmp/tiled-new-x.txt", "mv ~/Documents/taxes ~/Desktop/old", "echo x >> ~/Documents/a.txt",
            "mv 'é.txt' other.txt", "mkdir ~/Desktop/x; mv a.txt ~/Desktop/x/", "cd src && mv c.txt ../",
        ]);
    }

    #[test]
    fn nothing_is_overwritten_or_lost() {
        world().all(None, &[
            "rm a.txt", "rm -rf src", "rmdir empty", "unlink a.txt", "echo x > a.txt", "> a.txt", ": > a.txt", "echo x >| a.txt", "cp a.txt b.txt", "mv a.txt b.txt", "mv -f a.txt b.txt", "mv a.txt A.TXT",
            "mv a.txt src", "mv a.txt src/", "cp ~/Documents/a.txt .", "mv a.txt x && mv b.txt x", "mv a.txt x; mv b.txt X", "mv a.txt x/", "mv a.txt b.txt x", "mv a.txt src/a.txt empty",
            "mv a.txt src/c.txt && mv b.txt a.txt", "mv src/a.txt empty/ && mv a.txt empty/", "false && mkdir x; mv a.txt x; mv b.txt x", "true || mkdir x && mv a.txt x && mv b.txt x",
            "mkdir x | mv a.txt x", "mv src/*.txt . ", "mv src/c.txt . && mv *.txt empty/", "mv a.txt /tmp/", "mv a.txt /dev/null", "mv ~/Documents ~/Desktop/", "mv . ../x", "mv ../site ../x", "cp a.txt /dev/disk0",
            "truncate -s 0 a.txt", "tee a.txt", "echo x | tee a.txt", "dd if=a.txt of=b.txt", "sort -o a.txt b.txt", "uniq a.txt b.txt", "find . -delete", "find . -name x -exec rm {} \\;", "find . -fprint a.txt",
            "sed -i '' s/a/b/ a.txt", "sed -n 'w b.txt' a.txt", "ln -sf a.txt b.txt", "mv a.txt ~/.Trash/", "mv a.txt \"é.txt\"", "mv a.txt \"e\u{301}.txt\"", "mv a.txt n\u{e9}w && mv b.txt ne\u{301}w",
            "mv a.txt b.txt -n", "mv a.txt new -v", "cat a.txt -n >> -n", "echo x > -n; cat -n a.txt", "cat a.txt >> a.txt", "cat *.txt >> a.txt", "cat < a.txt >> a.txt", "cat a.txt | head >> a.txt", "grep -r x src > src/found", "cat *.txt | grep x > y.txt", "sed -n '1,9p' a.txt >> a.txt",
            "touch x && echo hi > x", "echo a > n; mv n m; echo b > n", "ls | xargs rm", "cp -R src/ empty", "cp a.txt .git", "mkdir .git", "echo x > .git/hooks/pre-commit", "touch ~/.zprofile", "cp a.txt ~/bin/ls", "mkdir -p ~/bin", "echo x >> ~/.zshrc",
            "echo x > ~/Library/LaunchAgents/x.plist", "cp a.txt /Applications/", "cp .env env.txt", "cp server.pem x.txt", "mv keys x", "mv keys/ x", "cp -R src x", "touch /etc/x",
        ]);
    }

    #[test]
    fn programs_and_unclear_commands_ask() {
        world().all(None, &[
            "", "python3 x.py", "npm test", "./a.sh", "sh a.txt", "source a.txt", "eval ls", "sudo ls", "env ls", "xargs ls", "awk 1 a.txt", "perl -e 1", "osascript -e 1", "open a.txt", "curl https://example.com",
            "brew install x", "kill 1", "defaults write x y 1", "ls $HOME", "ls $(rm a.txt)", "ls `rm a.txt`", "echo \"$(rm a.txt)\"", "echo \"`rm a.txt`\"", "ls & rm a.txt", "ls |& cat", "cat <(ls)", "cat << EOF\nx\nEOF",
            "ls {a,b}", "=ls", "X=1 ls", "ls; rm a.txt", "ls\nrm a.txt", "ls || rm a.txt", "(ls)", "if true; then ls; fi", "ls ~root", "ls a[bc]", "cat 'a", "cat \"a", "ls \\", "ls ;; ls", "ls &&", "&& ls", "| ls",
            "command ls", "/bin/ls", "\\rm a.txt", "'rm' a.txt", "r\"m\" a.txt", "ls 3> x", "ls >& x", "ls &> x", "tail -f a.txt", "rg --pre ./x y", "sort --compress-program=./x a.txt", "tree -o a.txt", "ls -Z", "ls > *.txt",
            "date 010100002030", "cd .. ; cd - ", "ls && cd src; cat a.txt", "cd src || ls", "ls\r", "printf -v x y", "grep * a.txt", "echo ok\0",
        ]);
    }

    #[test]
    fn looking_at_and_saving_to_git_is_safe() {
        let w = world().repository();
        w.all(Some(Level::Read), &["git status", "git status -sb", "git log --oneline -5", "git diff", "git diff --stat a.txt", "git --no-pager log -n 3", "git branch -a", "git show HEAD:a.txt", "cd src && git status"]);
        w.all(Some(Level::Change), &["git add .", "git add -A && git commit -m \"new site\"", "git commit -am 'x'", "echo x > new.txt && git add new.txt"]);
        w.all(None, &[
            "git push", "git reset --hard", "git checkout .", "git clean -fd", "git rm a.txt", "git stash", "git commit", "git commit --amend -m x", "git branch -D x", "git diff --output=a.txt", "git diff --ext-diff",
            "git -c core.fsmonitor=./x status", "git config core.fsmonitor ./x", "git add server.pem", "git show HEAD:.env", "git diff /dev/null ../../.zshrc", "git remote add x y", "git", "git tag -d x",
        ]);
    }

    #[test]
    fn git_shows_no_secret_it_keeps() {
        let w = world().repository();
        let git = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(&w.judge.dir).status().unwrap().success());
        git(&["add", "a.txt", "src/a.txt", "src/c.txt", "é.txt"]);
        assert_eq!(tracked(&w.judge.dir.join(".git")).unwrap().iter().map(|f| f.1.as_str()).collect::<Vec<_>>(), ["a.txt", "a.txt", "c.txt", "é.txt"]);
        w.all(Some(Level::Read), &["git diff", "git log -p", "git show"]); // .env is there, but git does not keep it
        w.all(None, &["git diff src ~/Documents", "git diff a.txt ~/Documents/a.txt"]);
        git(&["add", "server.pem"]);
        w.all(None, &["git diff", "git log -p", "git show"]);
        w.all(Some(Level::Read), &["git status", "git log --stat"]);
        fs::write(w.judge.dir.join(".git/index"), "DIRC broken").unwrap();
        w.all(None, &["git status", "git diff"]);
    }

    #[test]
    fn a_repository_that_runs_programs_asks() {
        for settings in ["[core]\nfsmonitor = ./x\n", "[core] fsmonitor = ./x\n", "[CORE]\n\tFSMonitor=./x", "[include]\npath = x\n", "[filter \"x\"]\nclean = ./x\n", "[core]\nhooksPath = .husky\n", "[diff \"a]b\"]\ntextconv=./x"] {
            let w = world().repository();
            fs::write(w.judge.dir.join(".git/config"), settings).unwrap();
            w.all(None, &["git status", "git diff", "git add .", "git commit -m x"]);
        }
        let w = world().repository();
        fs::write(w.judge.dir.join(".git/hooks/pre-commit"), "x").unwrap();
        w.all(None, &["git commit -m x"]);
        w.all(Some(Level::Read), &["git status"]);
        fs::write(w.judge.dir.join(".git/hooks/post-index-change"), "x").unwrap();
        w.all(None, &["git status"]);
        let w = world().repository();
        fs::create_dir(w.judge.dir.join("inner")).unwrap();
        for args in ["init -q inner", "-C inner -c user.name=x -c user.email=x commit -q --allow-empty -m x", "add inner"] {
            assert!(Command::new("git").args(args.split(' ')).current_dir(&w.judge.dir).stderr(std::process::Stdio::null()).status().unwrap().success());
        }
        w.all(None, &["git status"]);
        let w = world();
        w.all(None, &["git status"]);
    }

    #[test]
    fn whole_mac_chats_keep_private_places_private() {
        let w = world().whole();
        assert_eq!(w.judge.command("echo x >> /private/tmp/tiled-old.txt", &w.judge.dir), Some(Level::Change), "a new file");
        w.all(Some(Level::Read), &["ls -la", "cat Documents/letter.txt", "find . -name '*.pdf'"]);
        w.all(Some(Level::Change), &["mkdir Desktop/new", "mv Documents/letter.txt Desktop/"]);
        w.all(Some(Level::Edit), &["echo x >> Documents/a.txt"]);
        w.all(None, &["cat .zshrc", "ls .ssh", "ls Library", "mv Documents x", "mv .zshrc x", "grep -r x .", "touch .x", "cat Documents/passwords.txt"]);
    }

    #[test]
    fn a_search_never_prints_keys_or_follows_links() {
        let w = world();
        let dir = &w.judge.dir;
        w.all(None, &["grep -r site .", "rg site", "diff -r src ~/Documents", "diff -r . src"]);
        for f in [".env", "server.pem"] {
            fs::remove_file(dir.join(f)).unwrap();
        }
        w.all(Some(Level::Read), &["grep -r site .", "rg site"]);
        w.all(None, &["diff -r src empty", "diff -r . src", "grep -R site .", "rg -L site"]);
        fs::write(dir.join("src/passwords.csv"), "x").unwrap();
        w.all(None, &["grep -r site .", "rg site src"]);
    }

    /// Many Mac programs take a flag after the first file as a file.
    #[test]
    fn a_file_can_be_named_like_a_flag() {
        let w = world();
        w.all(Some(Level::Read), &["cat a.txt -n"]);
        fs::write(w.judge.dir.join("-n"), "x").unwrap();
        w.all(None, &["cat a.txt -n", "cat a.txt -n >> -n", "cat *", "mv * empty"]);
    }

    fn request(action: &str, resources: &[&str], metadata: Value) -> Permission {
        Permission { action: action.into(), resources: resources.iter().map(|r| r.to_string()).collect(), metadata, ..Default::default() }
    }

    #[test]
    fn the_other_tools_follow_the_same_rules() {
        let w = world();
        let ask = |action: &str, resources: &[&str], metadata: Value| w.judge.request(&request(action, resources, metadata), None);
        let home = |f: &str| w.judge.home.join(f).display().to_string();
        assert_eq!(ask("read", &["a.txt"], Value::Null), Some(Level::Read));
        assert_eq!(ask("read", &[&home("Documents/a.txt")], Value::Null), Some(Level::Read));
        for f in [".zshrc", "Library/x", "Documents/passwords.txt", ".ssh/id_ed25519"] {
            assert_eq!(ask("read", &[&home(f)], Value::Null), None, "{f}");
        }
        assert_eq!(ask("read", &["a.txt", "keys/id_ed25519"], Value::Null), None);
        assert_eq!(ask("read", &[], Value::Null), None);
        assert_eq!(ask("grep", &["x"], json!({ "path": home("Documents/taxes") })), Some(Level::Read));
        assert_eq!(ask("grep", &["x"], json!({ "path": home("Documents") })), None); // passwords.txt
        assert_eq!(ask("grep", &["x"], json!({ "path": home("") })), None);
        assert_eq!(ask("grep", &["x"], json!({ "path": "." })), None);
        assert_eq!(ask("glob", &["*.pdf"], json!({ "path": home("") })), Some(Level::Read));
        assert_eq!(ask("glob", &["../.ssh/*"], json!({ "path": "." })), None);
        assert_eq!(ask("external_directory", &["/x/*"], Value::Null), Some(Level::Read));
        assert_eq!(ask("websearch", &["x"], Value::Null), Some(Level::Read));
        assert_eq!(ask("something new", &["x"], Value::Null), None);
        for url in ["https://example.com", "http://www.example.com:8080/a?b=c@d"] {
            assert_eq!(ask("webfetch", &[url], Value::Null), Some(Level::Read), "{url}");
        }
        for url in ["http://localhost:1234", "http://127.0.0.1", "http://127.1", "http://0x7f.1", "http://[::1]/", "http://printer.local", "http://a@example.com", "file:///etc/passwd", "http://router", "https://1.1.1.1\\@x.com", ""] {
            assert_eq!(ask("webfetch", &[url], Value::Null), None, "{url}");
        }
        let shell = |input: Value| w.judge.request(&request("shell", &["ls"], Value::Null), Some(&input));
        assert_eq!(shell(json!({ "command": "ls" })), Some(Level::Read));
        assert_eq!(shell(json!({ "command": "cat id_ed25519", "workdir": "keys" })), None);
        assert_eq!(shell(json!({ "command": "ls", "workdir": 5 })), None);
        assert_eq!(shell(json!({ "text": "ls" })), None);
        assert_eq!(ask("shell", &["ls"], Value::Null), None);
    }

    #[test]
    fn edits_are_safe_when_something_is_left() {
        let w = world();
        let edit = |file: &str, status: &str, patch: &str, input: Value| {
            let files = json!({ "files": [{ "file": file, "status": status, "patch": patch }] });
            w.judge.request(&request("edit", &[file], files), Some(&input))
        };
        let part = || json!({ "oldString": "a", "newString": "b" });
        let whole = || json!({ "content": "b" });
        let outside = w.judge.home.join("Documents/a.txt").display().to_string();
        assert_eq!(edit("a.txt", "modified", "@@ -1 +1 @@", part()), Some(Level::Edit));
        assert_eq!(edit("a.txt", "modified", "@@ -1 +1 @@", whole()), Some(Level::Edit));
        assert_eq!(edit("new.txt", "added", "@@ -0,0 +1 @@", whole()), Some(Level::Change));
        assert_eq!(edit(&outside, "modified", "@@ -1 +1 @@", part()), Some(Level::Change));
        assert_eq!(edit(&outside, "modified", "@@ -1 +1 @@", whole()), None);
        assert_eq!(edit("a.txt", "modified", "@@ -1,1 +0,0 @@", whole()), None);
        assert_eq!(edit("a.txt", "deleted", "@@ -1 +1 @@", part()), None);
        for file in [".env", "server.pem", "src/rc", "keys/x", ".git/config", "src/.GIT/hooks/x"] {
            assert_eq!(edit(file, "modified", "@@ -1 +1 @@", part()), None, "{file}");
        }
        assert_eq!(w.judge.request(&request("edit", &["a.txt"], Value::Null), None), None);
    }

    /// Runs random commands that pass, in the real shell. What was in the files must all still be there.
    #[test]
    fn random_commands_that_pass_never_lose_anything() {
        let shapes = [
            "mv @ @", "mv @ @", "mv @ @", "mv @ @ @", "mv -n @ @", "cp @ @", "cp @ @", "cp -R @ @", "cp -a @ @", "mkdir @", "mkdir -p @", "touch @", "echo x > @", "echo x >> @", "cat @ > @", "cat @ >> @",
            "cat @ | head > @", "cat < @ >> @", "cat @", "cd @", "ls @", "false", "true", "mv @", "@ @", "cat @ @ -n >> @", "mv @ @ -v",
        ];
        let words = [
            "a.txt", "a.txt", "b.txt", "'é.txt'", "\"e\u{301}.txt\"", "*.txt", "src/*.txt", "src", "src/", "empty", "empty/", "x", "x", "x", "X", "x/", "x/y", "./x", ".", "..", "../x", "~/Desktop",
            "~/Desktop/x", "src/a.txt", "src/c.txt", "A.TXT", "?.txt", "-n", "keys", "src/rc", "\\ ", "''", "~/Documents/a.txt", "*", "src/x", "empty/a.txt",
        ];
        let joins = ["&&", "&&", ";", ";", "||", "|", "\n"];
        let mut seed = 7_u64;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        fn contents(folder: &Path, all: &mut BTreeSet<String>) {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    contents(&entry.path(), all);
                } else if kind.is_file() {
                    let text = fs::read_to_string(entry.path()).unwrap();
                    all.insert(text.lines().next().unwrap_or_default().split("x\n").next().unwrap().to_string());
                }
            }
        }
        let (mut ran, mut changed) = (0, 0);
        let odd = || {
            let w = world();
            fs::write(w.judge.dir.join("-n"), "site -n").unwrap();
            w
        };
        let mut w = odd();
        for _ in 0..400_000 {
            let mut command = String::new();
            for n in 0..1 + next(4) {
                if n > 0 {
                    command += joins[next(joins.len())];
                }
                for c in shapes[next(shapes.len())].chars() {
                    if c == '@' { command += words[next(words.len())] } else { command.push(c) }
                }
            }
            let Some(level) = w.run(&command) else { continue };
            if level == Level::Read && next(20) > 0 {
                continue;
            }
            let base = w.judge.home.parent().unwrap().to_path_buf();
            let mut before = BTreeSet::new();
            contents(&base, &mut before);
            let done = Command::new("/bin/zsh").args(["-c", &format!("ulimit -f 20\nsetopt nonomatch\n{command}")]).current_dir(&w.judge.dir).env("HOME", &w.judge.home).stdin(std::process::Stdio::null()).output().unwrap();
            assert!(!String::from_utf8_lossy(&done.stderr).contains("limit"), "{command:?} never ends");
            assert!(done.status.code().is_some_and(|c| c < 128), "{command:?} was stopped");
            let mut after = BTreeSet::new();
            contents(&base, &mut after);
            for text in &before {
                assert!(after.iter().any(|t| t.starts_with(text.as_str())), "{command:?} lost {text:?}: {after:?}");
            }
            assert!(!String::from_utf8_lossy(&done.stdout).contains("home ."), "{command:?} showed something private");
            ran += 1;
            changed += usize::from(level != Level::Read);
            w = odd();
            if changed >= 400 {
                break;
            }
        }
        assert!(changed >= 200, "only {changed} of {ran} changed something");
    }
}
