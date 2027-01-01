use std::collections::HashSet;
use std::sync::OnceLock;

use crate::orthography;
use crate::viet::{self, InputMethod};

/// Substrings and letter clusters characteristic of English that rarely or never occur in Vietnamese Telex.
pub const ENGLISH_PATTERNS: &[&str] = &[
    "ion", "ght", "ck", "tch", "rch", "ext", "ould", "ight", "tion", "sion", "ment", "ness",
    "ship", "able", "ible", "ance", "ence", "ious", "eous", "ough", "augh", "eigh", "dge", "ful",
    "less", "ward", "wise", "hood", "ify", "ize", "ise", "sourc", "cours", "resourc", "eav", "eau",
    "iew", "sch", "shr", "thr", "spl", "spr", "squ", "str", "wh", "kn", "gn", "pn", "mn", "mb",
    "bt", "lf", "lk", "lm", "ln", "lp", "lt", "mp", "nd", "nt", "sk", "sp", "st", "ct", "ft", "pt",
    "xt",
];

/// Common English words that collide with Vietnamese Telex tone or shape keys (excluding valid Vietnamese syllables).
const ENGLISH_WORDS_BASE: &[&str] = &[
    "about",
    "account",
    "add",
    "added",
    "adding",
    "admin",
    "after",
    "alert",
    "already",
    "also",
    "alter",
    "always",
    "amount",
    "another",
    "any",
    "api",
    "app",
    "application",
    "apply",
    "apps",
    "around",
    "array",
    "ascii",
    "async",
    "audio",
    "auth",
    "auto",
    "await",
    "back",
    "bad",
    "battery",
    "before",
    "best",
    "better",
    "between",
    "bluetooth",
    "body",
    "bool",
    "boolean",
    "border",
    "bottom",
    "break",
    "browse",
    "browser",
    "browsers",
    "buffer",
    "buffers",
    "build",
    "building",
    "builds",
    "button",
    "buttons",
    "byte",
    "bytes",
    "cable",
    "cache",
    "camera",
    "cancel",
    "case",
    "cases",
    "center",
    "change",
    "changed",
    "changes",
    "changing",
    "chars",
    "charset",
    "check",
    "checked",
    "checking",
    "checks",
    "class",
    "classes",
    "clean",
    "clear",
    "cleared",
    "click",
    "clicked",
    "clicks",
    "close",
    "closed",
    "cloud",
    "code",
    "codes",
    "coding",
    "color",
    "colors",
    "config",
    "configure",
    "confirm",
    "const",
    "content",
    "contents",
    "convert",
    "converter",
    "copy",
    "count",
    "counter",
    "country",
    "couple",
    "course",
    "courses",
    "create",
    "created",
    "css",
    "dark",
    "data",
    "database",
    "debug",
    "decoder",
    "default",
    "delete",
    "deleted",
    "detail",
    "details",
    "device",
    "devices",
    "dialog",
    "different",
    "disable",
    "disabled",
    "discourse",
    "display",
    "domain",
    "domains",
    "double",
    "download",
    "dpi",
    "drag",
    "drive",
    "driver",
    "drop",
    "during",
    "each",
    "edge",
    "edit",
    "edited",
    "editing",
    "enable",
    "enabled",
    "encoder",
    "encoding",
    "end",
    "enough",
    "enum",
    "error",
    "errors",
    "even",
    "event",
    "events",
    "every",
    "example",
    "examples",
    "export",
    "exports",
    "false",
    "feature",
    "features",
    "file",
    "files",
    "filter",
    "filters",
    "find",
    "first",
    "flour",
    "focus",
    "focused",
    "folder",
    "folders",
    "font",
    "fonts",
    "footer",
    "form",
    "format",
    "forms",
    "forward",
    "found",
    "four",
    "fourth",
    "frame",
    "frames",
    "from",
    "function",
    "functions",
    "gave",
    "give",
    "given",
    "good",
    "graph",
    "great",
    "ground",
    "group",
    "groups",
    "guest",
    "guide",
    "hash",
    "hdmi",
    "header",
    "headers",
    "heap",
    "height",
    "help",
    "here",
    "hidden",
    "hide",
    "high",
    "history",
    "home",
    "hook",
    "host",
    "hosts",
    "hotkey",
    "hour",
    "hourly",
    "hours",
    "house",
    "html",
    "http",
    "https",
    "icon",
    "icons",
    "image",
    "images",
    "import",
    "imports",
    "index",
    "indexes",
    "info",
    "input",
    "inputs",
    "insert",
    "install",
    "installed",
    "internal",
    "internet",
    "into",
    "issue",
    "issues",
    "item",
    "items",
    "json",
    "just",
    "kept",
    "key",
    "keyboard",
    "keys",
    "knew",
    "know",
    "known",
    "large",
    "last",
    "latin",
    "least",
    "left",
    "less",
    "lexer",
    "libraries",
    "library",
    "light",
    "line",
    "lines",
    "link",
    "linked",
    "links",
    "list",
    "lists",
    "load",
    "loaded",
    "local",
    "log",
    "login",
    "logout",
    "logs",
    "look",
    "looked",
    "looking",
    "looks",
    "loud",
    "made",
    "make",
    "manual",
    "margin",
    "market",
    "match",
    "matches",
    "memory",
    "menu",
    "menus",
    "message",
    "messages",
    "method",
    "methods",
    "mode",
    "modes",
    "module",
    "modules",
    "monitor",
    "more",
    "most",
    "mount",
    "mouse",
    "mouth",
    "move",
    "moved",
    "name",
    "named",
    "names",
    "need",
    "needed",
    "needs",
    "network",
    "never",
    "new",
    "next",
    "node",
    "nodes",
    "note",
    "notes",
    "null",
    "number",
    "numbers",
    "oauth",
    "object",
    "objects",
    "often",
    "old",
    "only",
    "onto",
    "open",
    "opened",
    "option",
    "options",
    "order",
    "orders",
    "other",
    "our",
    "ours",
    "out",
    "output",
    "outputs",
    "over",
    "package",
    "packages",
    "padding",
    "page",
    "pages",
    "panel",
    "panels",
    "parser",
    "password",
    "paste",
    "path",
    "paths",
    "photo",
    "photos",
    "port",
    "ports",
    "pour",
    "power",
    "previous",
    "price",
    "private",
    "problem",
    "problems",
    "process",
    "processes",
    "profile",
    "project",
    "projects",
    "protected",
    "proud",
    "public",
    "queries",
    "query",
    "queue",
    "read",
    "reader",
    "readonly",
    "receive",
    "received",
    "redo",
    "refresh",
    "release",
    "reload",
    "remote",
    "remove",
    "removed",
    "replace",
    "request",
    "requests",
    "research",
    "reset",
    "resize",
    "resource",
    "resources",
    "response",
    "result",
    "results",
    "return",
    "returns",
    "right",
    "rough",
    "round",
    "route",
    "router",
    "routine",
    "same",
    "save",
    "saved",
    "scale",
    "screen",
    "screens",
    "script",
    "scripts",
    "search",
    "second",
    "security",
    "select",
    "selected",
    "send",
    "sent",
    "serve",
    "server",
    "servers",
    "service",
    "services",
    "setting",
    "settings",
    "share",
    "shared",
    "sharing",
    "sheet",
    "sheets",
    "short",
    "shortcut",
    "show",
    "shown",
    "site",
    "sites",
    "small",
    "some",
    "sometimes",
    "sort",
    "sorted",
    "sound",
    "soup",
    "sour",
    "source",
    "sourced",
    "sources",
    "sourcing",
    "south",
    "stack",
    "start",
    "started",
    "state",
    "states",
    "static",
    "status",
    "still",
    "stop",
    "stopped",
    "storage",
    "store",
    "stream",
    "string",
    "strings",
    "struct",
    "style",
    "styles",
    "support",
    "supported",
    "supporting",
    "supports",
    "switch",
    "sync",
    "system",
    "table",
    "tables",
    "take",
    "taken",
    "task",
    "tasks",
    "telex",
    "test",
    "testing",
    "tests",
    "text",
    "theme",
    "themes",
    "there",
    "think",
    "third",
    "though",
    "thought",
    "thread",
    "threads",
    "through",
    "toggle",
    "toggled",
    "token",
    "tokens",
    "took",
    "tool",
    "tools",
    "touch",
    "tough",
    "tour",
    "tourist",
    "trace",
    "trouble",
    "tuple",
    "turn",
    "type",
    "typed",
    "types",
    "under",
    "undo",
    "unicode",
    "update",
    "updated",
    "upload",
    "upon",
    "uri",
    "url",
    "usb",
    "use",
    "used",
    "user",
    "users",
    "uses",
    "using",
    "usually",
    "value",
    "values",
    "version",
    "versions",
    "very",
    "video",
    "videos",
    "view",
    "viewer",
    "views",
    "vni",
    "void",
    "want",
    "wanted",
    "wants",
    "warning",
    "warnings",
    "web",
    "website",
    "what",
    "when",
    "where",
    "which",
    "who",
    "whom",
    "whose",
    "why",
    "width",
    "wifi",
    "window",
    "windows",
    "with",
    "without",
    "word",
    "words",
    "work",
    "worked",
    "working",
    "works",
    "world",
    "worse",
    "worst",
    "write",
    "writer",
    "xml",
    "your",
    "yours",
    "yourself",
    "youth",
    "zoom",
];

/// Extra words from the 6,000 most frequent English words and common developer/brand names.
const MORE_ENGLISH_WORDS: &[&str] = &[
    "amazon",
    "amazing",
    "asus",
    "away",
    "awk",
    "basis",
    "boats",
    "boost",
    "boxes",
    "busy",
    "buyer",
    "buyers",
    "chief",
    "chosen",
    "core",
    "cursor",
    "deep",
    "discs",
    "does",
    "doors",
    "dose",
    "eur",
    "exe",
    "gene",
    "genes",
    "genre",
    "gets",
    "goes",
    "goto",
    "guns",
    "guys",
    "hire",
    "horse",
    "horses",
    "kansas",
    "kings",
    "lenses",
    "lies",
    "life",
    "major",
    "maps",
    "mins",
    "nasa",
    "nginx",
    "nose",
    "nurse",
    "nurses",
    "off",
    "pair",
    "peer",
    "pets",
    "pics",
    "piece",
    "pieces",
    "poems",
    "poor",
    "pose",
    "pure",
    "puts",
    "rings",
    "rooms",
    "rose",
    "roses",
    "says",
    "seem",
    "seemed",
    "seems",
    "sure",
    "teens",
    "things",
    "those",
    "ties",
    "tire",
    "tons",
    "trips",
    "troops",
    "venezuela",
    "versus",
    "vertex",
    "yes",
    // Common 4+ letter English words with doubled Telex tone letters (ss/ff/rr)
    "access",
    "address",
    "affair",
    "affect",
    "afford",
    "arrange",
    "arrest",
    "arrive",
    "arrow",
    "assert",
    "asset",
    "assign",
    "assist",
    "assume",
    "assure",
    "barrel",
    "barrier",
    "bass",
    "berry",
    "bless",
    "borrow",
    "boss",
    "buff",
    "carrier",
    "carry",
    "chess",
    "cliff",
    "coffee",
    "correct",
    "cross",
    "cuff",
    "currency",
    "current",
    "curry",
    "diff",
    "differ",
    "discuss",
    "dress",
    "effect",
    "effort",
    "fashion",
    "ferry",
    "floss",
    "furry",
    "fuss",
    "glass",
    "gloss",
    "grass",
    "gross",
    "guess",
    "horrible",
    "horror",
    "hurry",
    "impress",
    "kiss",
    "laura",
    "lesson",
    "loss",
    "marry",
    "mary",
    "mass",
    "massage",
    "merry",
    "mess",
    "mirror",
    "miss",
    "missing",
    "mission",
    "narrow",
    "offer",
    "office",
    "officer",
    "official",
    "offline",
    "offset",
    "overridden",
    "override",
    "pass",
    "passage",
    "passing",
    "passion",
    "passport",
    "possible",
    "press",
    "pressing",
    "puff",
    "session",
    "sniff",
    "sorrow",
    "sorry",
    "staff",
    "stiff",
    "stuff",
    "success",
    "suffer",
    "suffix",
    "supplies",
    "supply",
    "suppose",
    "supposed",
    "terrible",
    "terror",
    "tissue",
    "toss",
    "traffic",
    "two",
    "dad",
    "daddy",
    "dead",
    "deed",
    "did",
    "died",
    "dud",
    "dyed",
    "warrior",
    "warriors",
    "worries",
    "worry",
    "worrying",
    "accessed",
    "accesses",
    "accessing",
    "addressed",
    "addresses",
    "addressing",
    "affairs",
    "affected",
    "affecting",
    "affects",
    "arranged",
    "arranging",
    "arrays",
    "arrested",
    "arresting",
    "arrived",
    "arriving",
    "arrows",
    "asserted",
    "asserting",
    "asserts",
    "assets",
    "assigned",
    "assigning",
    "assigns",
    "assisted",
    "assisting",
    "assumed",
    "assuming",
    "assured",
    "barriers",
    "berries",
    "blessed",
    "borrowed",
    "borrowing",
    "bosses",
    "buffering",
    "carriers",
    "carries",
    "carrying",
    "corrected",
    "correctly",
    "crossed",
    "crossing",
    "currently",
    "differing",
    "differs",
    "diffs",
    "discussed",
    "discussing",
    "dressed",
    "effective",
    "effects",
    "efforts",
    "ferries",
    "guessed",
    "hurries",
    "hurrying",
    "lessons",
    "losses",
    "marries",
    "marrying",
    "mirrors",
    "missed",
    "misses",
    "offered",
    "offering",
    "offers",
    "offices",
    "overriding",
    "passed",
    "passes",
    "passwords",
    "possibly",
    "pressed",
    "processing",
    "sessions",
    "successful",
    "suffered",
    "suffering",
    "suffers",
];

fn english_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut s = HashSet::with_capacity(ENGLISH_WORDS_BASE.len() + MORE_ENGLISH_WORDS.len());
        s.extend(ENGLISH_WORDS_BASE.iter().copied());
        s.extend(MORE_ENGLISH_WORDS.iter().copied());
        s
    })
}

pub fn is_known_english_word(word: &str) -> bool {
    let lower: String = word.chars().map(viet::to_lower_char).collect();
    let clean = orthography::strip_digits(&lower);
    english_words().contains(clean.as_str())
}

/// Choose between `raw` (omitting RepeatKeyUndo keys, e.g. `verrsion` -> `version`) and `full_raw`
/// (keeping all typed keys, e.g. `password` -> `password`, `error` -> `error`, `pass` -> `pass`).
/// Uses exact dictionary lookup on `full_raw` so manual-undo prefixes like `affter`/`arrea` never
/// corrupt valid English words (`after`/`area`).
pub fn choose_english_restore<'a>(raw: &'a str, full_raw: &'a str) -> &'a str {
    if raw == full_raw {
        return raw;
    }
    let r_low =
        orthography::strip_digits(&raw.chars().map(viet::to_lower_char).collect::<String>());
    let f_low = orthography::strip_digits(
        &full_raw
            .chars()
            .map(viet::to_lower_char)
            .collect::<String>(),
    );
    if english_words().contains(r_low.as_str()) {
        return raw;
    }
    if f_low.chars().count() >= 4 && english_words().contains(f_low.as_str()) {
        return full_raw;
    }
    raw
}

/// True when a word that underwent `RepeatKeyUndo` matches an exact 4+ letter English word in
/// `full_raw` (e.g. `pass`, `sorry`, `buffer`, `password`, `message`, `office`, `error`) while
/// `raw` itself is not a known English word (leaving `ass` -> `as`, `verr` -> `ver`, `off` -> `of`
/// and manual undos like `verrsion` -> `version` intact).
pub fn should_restore_doubled_on_boundary(raw: &str, full_raw: &str) -> bool {
    if raw == full_raw {
        return false;
    }
    let r_low =
        orthography::strip_digits(&raw.chars().map(viet::to_lower_char).collect::<String>());
    let f_low = orthography::strip_digits(
        &full_raw
            .chars()
            .map(viet::to_lower_char)
            .collect::<String>(),
    );
    if english_words().contains(r_low.as_str()) {
        return false;
    }
    f_low.chars().count() >= 4 && english_words().contains(f_low.as_str())
}

/// True when the raw input ends with `<Telex tone key><coda letter>` (e.g. "st" in "xuaast", "sp" in "caasp")
/// and the transformed word is already a shaped, toned Vietnamese syllable ending with that coda.
pub fn is_valid_tone_plus_coda_ending(raw_lower: &str, transformed: &str, pattern: &str) -> bool {
    let pat_chars: Vec<char> = pattern.chars().collect();
    if pat_chars.len() != 2 || raw_lower.chars().count() < 4 || transformed.chars().count() < 2 {
        return false;
    }
    if !raw_lower.ends_with(pattern) {
        return false;
    }
    let tone_key = pat_chars[0];
    let coda_char = pat_chars[1];
    if !"sfrxj".contains(tone_key) || !"cmnptk".contains(coda_char) {
        return false;
    }
    if !orthography::has_shape_mark(transformed)
        || viet::tone(transformed) == 0
        || !orthography::can_be_vietnamese_syllable(transformed)
    {
        return false;
    }
    let t_chars: Vec<char> = transformed.chars().collect();
    let v = orthography::nucleus_chars(&t_chars);
    if v.is_empty() {
        return false;
    }
    let post: Vec<char> = t_chars[v[v.len() - 1] + 1..]
        .iter()
        .map(|&c| viet::to_lower_char(c))
        .collect();
    if post.len() != 1 || post[0] != coda_char {
        return false;
    }
    let post_str: String = post.into_iter().collect();
    orthography::is_coda(&post_str)
}

/// Heuristic check for English/non-Vietnamese tokens that collide with Telex keys.
pub fn is_english_word_token(raw: &str, transformed: &str, method: InputMethod) -> bool {
    is_english_word_token_ext(raw, transformed, method, false, false, false, false)
}

#[allow(clippy::too_many_arguments)]
pub fn is_english_word_token_ext(
    raw: &str,
    transformed: &str,
    method: InputMethod,
    quick_telex: bool,
    allow_zfwj: bool,
    quick_start: bool,
    quick_end: bool,
) -> bool {
    if method == InputMethod::Vni {
        return false;
    }
    let raw_lower_full: String = raw.chars().map(viet::to_lower_char).collect();
    let raw_lower = orthography::strip_digits(&raw_lower_full);
    let raw_chars: Vec<char> = raw_lower.chars().collect();
    if raw_chars.len() < 3 {
        return false;
    }

    // 1. Detect known English words and common `-n't` contraction stems directly.
    if english_words().contains(raw_lower.as_str())
        || matches!(raw_lower.as_str(), "didn" | "doesn")
    {
        return true;
    }

    // 2. Detect common English substrings and endings (such as "version", "telex", "search").
    for &pat in ENGLISH_PATTERNS {
        let Some(byte_at) = raw_lower.find(pat) else {
            continue;
        };
        let char_at = raw_lower[..byte_at].chars().count();
        // "gi" + "on"/"ong" at the start of a word is Vietnamese (giòn, giọng), not the English suffix "-ion".
        if char_at == 1 && raw_chars[0] == 'g' && pat == "ion" {
            continue;
        }
        // Do not treat valid shaped Vietnamese "<toneKey><coda>" endings (e.g. "xuaast" -> "xuất", "caasp" -> "cấp") as English clusters.
        if is_valid_tone_plus_coda_ending(&raw_lower, transformed, pat) {
            continue;
        }
        return true;
    }

    // 3. A tone key typed twice is the Telex "undo" gesture. In a longer word it is almost always English
    // ("pass", "miss", "off", "carry", "mirror"), because the undo would drop one letter of the word.
    if raw_chars.len() >= 4 {
        for i in 1..raw_chars.len() {
            if raw_chars[i] == raw_chars[i - 1] && "sfrxj".contains(raw_chars[i]) {
                return true;
            }
        }
    }

    // 4. A mark (tone or shape) was applied but the word can no longer become a Vietnamese syllable ("answer", "express", "exit").
    if orthography::has_vietnamese_mark(transformed)
        && !orthography::can_be_vietnamese_syllable_ext(
            transformed,
            allow_zfwj,
            quick_start,
            quick_end,
        )
    {
        return true;
    }

    // 5. Detect English words with "our" followed by non-Vietnamese coda letters such as "source" or "course".
    if let Some(our_byte) = raw_lower.find("our") {
        let our_idx = raw_lower[..our_byte].chars().count();
        if our_idx + 3 < raw_chars.len() {
            let after_our = raw_chars[our_idx + 3];
            if "bcdfghjklmnpqrstvwxz".contains(after_our) && !"mnptck".contains(after_our) {
                return true;
            }
            if our_idx + 4 < raw_chars.len() && raw_chars[our_idx + 4] == 'e' {
                return true;
            }
        }
    }

    // 6. If a tone mark was applied and followed by additional letters that do not form a valid Vietnamese coda or Telex tone undo.
    if raw_chars.len() >= 4 && viet::tone(transformed) != 0 {
        let t_chars: Vec<char> = transformed.chars().collect();
        let v = orthography::nucleus_chars(&t_chars);
        if !v.is_empty() {
            let post_chars: Vec<char> = t_chars[v[v.len() - 1] + 1..]
                .iter()
                .map(|&c| viet::to_lower_char(c))
                .collect();
            let post: String = post_chars.iter().collect();
            if !post_chars.is_empty()
                && !orthography::is_coda_ext(&post, quick_end)
                && !(post_chars.len() == 1 && "sfrxj".contains(post_chars[0]))
            {
                return true;
            }
            // Multi-letter trailing consonants after a toned vowel in words like "search" ("seảch").
            if post_chars.len() >= 2 && !orthography::is_coda_ext(&post, quick_end) {
                return true;
            }
        }
    }

    // 7. Invalid onset cluster in a longer word (excluding consonant abbreviations like BDDS, LDD).
    let first_vowel = raw_chars.iter().position(|&c| "aeiouy".contains(c));
    match first_vowel {
        None => {
            if orthography::is_consonant_abbreviation_chars(&raw_chars) {
                return false;
            }
        }
        Some(fv) => {
            let prefix_raw: String = raw_chars[..fv].iter().collect();
            let mut prefix = prefix_raw.replace("dd", "d");
            if quick_telex {
                prefix = match prefix.as_str() {
                    "cc" => "ch".to_string(),
                    "gg" => "gi".to_string(),
                    "kk" => "kh".to_string(),
                    "nn" => "ng".to_string(),
                    "pp" => "ph".to_string(),
                    "qq" => "qu".to_string(),
                    "tt" => "th".to_string(),
                    _ => prefix,
                };
            }
            // In Telex / SimpleTelex2, standalone `w` after a valid onset acts as vowel `ư`
            // (e.g. `ngwoif` -> `người`, `ddwongf` -> `đường`, `trwongf` -> `trường`).
            let effective_prefix =
                if matches!(method, InputMethod::Telex | InputMethod::SimpleTelex2)
                    && prefix.len() > 1
                    && prefix.ends_with('w')
                    && transformed.chars().any(|ch| {
                        matches!(
                            ch,
                            'ư' | 'Ư'
                                | 'ứ'
                                | 'Ứ'
                                | 'ừ'
                                | 'Ừ'
                                | 'ử'
                                | 'Ử'
                                | 'ữ'
                                | 'Ữ'
                                | 'ự'
                                | 'Ự'
                        )
                    })
                    && orthography::ONSETS_BEFORE_U_HORN.contains(&&prefix[..prefix.len() - 1])
                {
                    &prefix[..prefix.len() - 1]
                } else {
                    prefix.as_str()
                };
            if effective_prefix.chars().count() > 3 {
                return true;
            }
            if !effective_prefix.is_empty()
                && !orthography::is_onset_ext(effective_prefix, allow_zfwj, quick_start)
                && !(effective_prefix == "g" && raw_chars[fv] == 'i')
            {
                return true;
            }
        }
    }
    false
}

/// User-maintained personal exception / English / technical word dictionary (`user_english.txt`, P1.5).
/// Words in this list are treated as English/non-Vietnamese and never receive Vietnamese diacritics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserDictionary {
    entries: Vec<String>,
    lower_set: HashSet<String>,
}

impl UserDictionary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, word: impl Into<String>) -> bool {
        let trimmed = word.into().trim().to_string();
        let lower = trimmed.to_ascii_lowercase();
        if lower.is_empty() || !self.lower_set.insert(lower) {
            return false;
        }
        self.entries.push(trimmed);
        true
    }

    pub fn remove(&mut self, word: &str) -> bool {
        let lower = word.trim().to_ascii_lowercase();
        if !self.lower_set.remove(&lower) {
            return false;
        }
        self.entries.retain(|w| w.to_ascii_lowercase() != lower);
        true
    }

    pub fn contains(&self, word: &str) -> bool {
        if self.lower_set.is_empty() {
            return false;
        }
        let lower = word.trim().to_ascii_lowercase();
        !lower.is_empty() && self.lower_set.contains(&lower)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(String::as_str)
    }

    pub fn semantic_eq(&self, other: &Self) -> bool {
        self.lower_set == other.lower_set
    }

    pub fn parse_text(text: &str) -> Self {
        let mut dict = Self::new();
        for raw in text.strip_prefix('\u{FEFF}').unwrap_or(text).lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            dict.insert(line);
        }
        dict
    }

    pub fn format_text(&self) -> String {
        self.entries.join("\n")
    }

    pub fn format_file(&self) -> String {
        let mut lines = Vec::with_capacity(self.entries.len() + 1);
        lines.push(
            "# seamora-key personal exception dictionary (one word per line; kept literal without Vietnamese accents)"
                .to_string(),
        );
        for w in &self.entries {
            lines.push(w.clone());
        }
        let mut out = lines.join("\n");
        out.push('\n');
        out
    }
}
