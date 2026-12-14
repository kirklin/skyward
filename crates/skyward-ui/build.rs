use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::{env, fs};
use toml::{Table, Value};

/// A language the pages speak: what the code calls it, the locale its file
/// in `locales` is named after, and what it is.
struct Language {
    variant: &'static str,
    tag: &'static str,
    doc: &'static str,
}

const fn language(variant: &'static str, tag: &'static str, doc: &'static str) -> Language {
    Language { variant, tag, doc }
}

/// The languages, in the order the language page lists them.
const LANGUAGES: &[Language] = &[
    language("Hans", "zh-Hans", "Chinese in simplified characters, as mainland China writes it."),
    language("Hant", "zh-Hant", "Chinese in traditional characters, as Taiwan writes it."),
    language("En", "en", "English."),
    language("Tr", "tr", "Turkish."),
    language("Ru", "ru", "Russian."),
    language("Uk", "uk", "Ukrainian."),
    language("Es", "es", "Spanish, as Spain and Latin America both read it."),
    language("PtBr", "pt-BR", "Portuguese, as Brazil writes it."),
    language("Id", "id", "Indonesian."),
    language("Vi", "vi", "Vietnamese."),
    language("De", "de", "German."),
    language("Fr", "fr", "French."),
    language("It", "it", "Italian."),
    language("Pl", "pl", "Polish."),
    language("Ja", "ja", "Japanese."),
];

/// The language every other is held to: each has its texts, with the same
/// values named in them, and the code that is written shows its words.
const REFERENCE: &str = "en";

/// The count a text that differs by number is chosen and written with.
const COUNT: &str = "n";

/// What a language file gives under a name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    /// A text, with the values it names in braces.
    Text(String),
    /// A text for each of the forms the language's numbers take, by the
    /// form's name in CLDR.
    Plural(BTreeMap<String, String>),
    /// Something the language does or does not do.
    Flag(bool),
}

/// A language file: the language's name written in it, and its messages by
/// the tables they are under and their own names.
struct Catalog {
    name: String,
    messages: BTreeMap<Vec<String>, Message>,
}

/// The forms CLDR knows numbers to take, as language files and
/// `PluralCategory` name them.
const FORMS: [(&str, PluralCategory); 6] = [
    ("zero", PluralCategory::Zero),
    ("one", PluralCategory::One),
    ("two", PluralCategory::Two),
    ("few", PluralCategory::Few),
    ("many", PluralCategory::Many),
    ("other", PluralCategory::Other),
];

fn main_languages() {
    let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("locales");
    println!("cargo:rerun-if-changed={}", folder.display());
    let known: BTreeSet<String> = LANGUAGES.iter().map(|l| format!("{}.toml", l.tag)).collect();
    for entry in fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(known.contains(&name), "locales/{name} is not the file of a language the pages speak");
    }
    let catalogs: Vec<Catalog> = LANGUAGES.iter().map(|l| read(&folder.join(format!("{}.toml", l.tag)), l.tag)).collect();
    let reference = &catalogs[LANGUAGES.iter().position(|l| l.tag == REFERENCE).unwrap()];
    for (language, catalog) in LANGUAGES.iter().zip(&catalogs) {
        check(language, catalog, reference);
    }
    let out = env::var("OUT_DIR").unwrap();
    fs::write(Path::new(&out).join("lang.rs"), languages(&catalogs).to_string()).unwrap();
    fs::write(Path::new(&out).join("texts.rs"), texts(&catalogs, reference).to_string()).unwrap();
}

/// Read the file of the language `tag`.
fn read(path: &Path, tag: &str) -> Catalog {
    let source = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let mut table: Table = source.parse().unwrap_or_else(|e| panic!("{tag}.toml: {e}"));
    let name = match table.remove("name") {
        Some(Value::String(name)) => name,
        other => panic!("{tag}.toml: `name` is to be the language's name, written in it, and is {other:?}"),
    };
    let mut messages = BTreeMap::new();
    for (key, value) in &table {
        match value {
            Value::Table(inner) if !is_plural(inner) => flatten(tag, &mut vec![key.clone()], inner, &mut messages),
            _ => panic!("{tag}.toml: `{key}` is to be a table of texts"),
        }
    }
    Catalog { name, messages }
}

/// Whether a table gives one text in the forms numbers take, and not texts
/// under their names.
fn is_plural(table: &Table) -> bool {
    table.contains_key("other") && table.iter().all(|(key, value)| FORMS.iter().any(|(form, _)| *form == key.as_str()) && value.is_str())
}

fn flatten(tag: &str, path: &mut Vec<String>, table: &Table, out: &mut BTreeMap<Vec<String>, Message>) {
    for (key, value) in table {
        path.push(key.clone());
        let at = path.join(".");
        assert!(syn::parse_str::<syn::Ident>(key).is_ok(), "{tag}.toml: `{at}` is not a name the code can call it by");
        assert!(*key == key.to_lowercase(), "{tag}.toml: `{at}` is to be written in small letters");
        match value {
            Value::String(text) => {
                out.insert(path.clone(), Message::Text(text.clone()));
            }
            Value::Boolean(flag) => {
                out.insert(path.clone(), Message::Flag(*flag));
            }
            Value::Table(inner) if is_plural(inner) => {
                let forms = inner.iter().map(|(form, text)| (form.clone(), text.as_str().unwrap().to_string())).collect();
                out.insert(path.clone(), Message::Plural(forms));
            }
            Value::Table(inner) => flatten(tag, path, inner, out),
            other => panic!("{tag}.toml: `{at}` is neither a text, a switch nor a table, but {other:?}"),
        }
        path.pop();
    }
}

/// The values a text names in braces, in the order it first names each. A
/// brace written twice stands for itself.
fn values(tag: &str, at: &str, text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let name: String = chars.by_ref().take_while(|&c| c != '}').collect();
                assert!(syn::parse_str::<syn::Ident>(&name).is_ok(), "{tag}.toml: `{at}` names {{{name}}}, which is not a value's name");
                if !names.contains(&name) {
                    names.push(name);
                }
            }
            '}' => panic!("{tag}.toml: `{at}` closes a brace it did not open"),
            _ => {}
        }
    }
    names
}

/// The values a message names, in the order it first names each: a text
/// that differs by number names its count first, and the rest as its form
/// for every other number does.
fn message_values(tag: &str, at: &str, message: &Message) -> Vec<String> {
    match message {
        Message::Text(text) => values(tag, at, text),
        Message::Plural(forms) => {
            let mut names = vec![COUNT.to_string()];
            for text in std::iter::once(&forms["other"]).chain(forms.values()) {
                for name in values(tag, at, text) {
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
            names
        }
        Message::Flag(_) => Vec::new(),
    }
}

/// The forms the numbers of the language `tag` take.
fn forms_of(tag: &str) -> BTreeSet<String> {
    let locale = Locale::try_from_str(tag).unwrap_or_else(|e| panic!("{tag} is not a locale: {e}"));
    let rules = PluralRules::try_new_cardinal(locale.into()).unwrap_or_else(|e| panic!("the plural rules of {tag}: {e}"));
    rules.categories().map(|c| FORMS.iter().find(|(_, form)| *form == c).unwrap().0.to_string()).collect()
}

/// Hold a language's file to the reference's: the same messages, each of
/// the same kind and naming the same values, and a text that differs by
/// number written in just the forms the language's numbers take.
fn check(language: &Language, catalog: &Catalog, reference: &Catalog) {
    let tag = language.tag;
    let name = |path: &Vec<String>| path.join(".");
    let missing: Vec<String> = reference.messages.keys().filter(|k| !catalog.messages.contains_key(*k)).map(name).collect();
    assert!(missing.is_empty(), "{tag}.toml lacks what {REFERENCE}.toml has: {}", missing.join(", "));
    let extra: Vec<String> = catalog.messages.keys().filter(|k| !reference.messages.contains_key(*k)).map(name).collect();
    assert!(extra.is_empty(), "{tag}.toml has what {REFERENCE}.toml lacks: {}", extra.join(", "));
    let forms = forms_of(tag);
    for (path, message) in &catalog.messages {
        let at = name(path);
        let theirs = &reference.messages[path];
        assert!(
            std::mem::discriminant(message) == std::mem::discriminant(theirs),
            "{tag}.toml: `{at}` is not of the kind it is in {REFERENCE}.toml"
        );
        let sorted = |m: &Message, tag: &str| message_values(tag, &at, m).into_iter().collect::<BTreeSet<String>>();
        let (named, wanted) = (sorted(message, tag), sorted(theirs, REFERENCE));
        assert!(named == wanted, "{tag}.toml: `{at}` names {named:?}, and in {REFERENCE}.toml it names {wanted:?}");
        if let Message::Plural(written) = message {
            let written: BTreeSet<String> = written.keys().cloned().collect();
            assert!(written == forms, "{tag}.toml: `{at}` is written for {written:?}, and the language's numbers take the forms {forms:?}");
        }
    }
}

/// The languages as the code has them.
fn languages(catalogs: &[Catalog]) -> TokenStream {
    let count = LANGUAGES.len();
    let variants: Vec<_> = LANGUAGES.iter().map(|l| format_ident!("{}", l.variant)).collect();
    let docs = LANGUAGES.iter().map(|l| l.doc);
    let tags = LANGUAGES.iter().map(|l| l.tag);
    let names = catalogs.iter().map(|c| c.name.as_str());
    quote! {
        /// A language the pages speak.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Lang {
            #(#[doc = #docs] #variants,)*
        }

        impl Lang {
            /// How many languages the pages speak.
            pub const COUNT: usize = #count;

            /// The languages, in the order the language page lists them.
            pub const ALL: [Lang; #count] = [#(Lang::#variants),*];

            /// The language as a locale, which [`Lang::for_locale`] reads
            /// back, and which its file of texts is named after.
            pub const fn tag(self) -> &'static str {
                match self {
                    #(Lang::#variants => #tags,)*
                }
            }

            /// The language's name, written in it.
            pub const fn name(self) -> &'static str {
                match self {
                    #(Lang::#variants => #names,)*
                }
            }
        }
    }
}

/// The messages under one table: its own, and the tables under it.
#[derive(Default)]
struct Module {
    messages: Vec<TokenStream>,
    modules: BTreeMap<String, Module>,
}

impl Module {
    fn tokens(&self) -> TokenStream {
        let messages = &self.messages;
        let modules = self.modules.iter().map(|(name, module)| {
            let (name, inner) = (format_ident!("{name}"), module.tokens());
            quote! { pub mod #name { #inner } }
        });
        quote! { #(#messages)* #(#modules)* }
    }
}

/// The texts as the code has them: a table as a module, a text that names
/// no value as a constant holding it in every language, one that names
/// values as a function that writes it with them, and a switch as a
/// constant holding how each language has it.
fn texts(catalogs: &[Catalog], reference: &Catalog) -> TokenStream {
    let mut root = Module::default();
    for (path, theirs) in &reference.messages {
        let (key, tables) = path.split_last().unwrap();
        let module = tables.iter().fold(&mut root, |module, table| module.modules.entry(table.clone()).or_default());
        let at = path.join(".");
        let each: Vec<&Message> = catalogs.iter().map(|c| &c.messages[path]).collect();
        module.messages.push(match theirs {
            Message::Flag(_) => {
                let name = format_ident!("{}", key.to_uppercase());
                let flags = each.iter().map(|m| matches!(m, Message::Flag(true)));
                quote! { pub const #name: [bool; crate::lang::Lang::COUNT] = [#(#flags),*]; }
            }
            Message::Text(text) if values(REFERENCE, &at, text).is_empty() => {
                let name = format_ident!("{}", key.to_uppercase());
                let written = each.iter().map(|m| match m {
                    Message::Text(text) => unbraced(text),
                    _ => unreachable!("checked to be a text"),
                });
                quote! {
                    #[doc = #text]
                    pub const #name: crate::lang::Text = [#(#written),*];
                }
            }
            Message::Text(text) => {
                let name = format_ident!("{key}");
                let given = values(REFERENCE, &at, text).into_iter().map(|v| format_ident!("{v}"));
                let arms = LANGUAGES.iter().zip(&each).map(|(l, m)| {
                    let variant = format_ident!("{}", l.variant);
                    let Message::Text(text) = m else { unreachable!("checked to be a text") };
                    quote! { crate::lang::Lang::#variant => format!(#text) }
                });
                quote! {
                    #[doc = #text]
                    pub fn #name(l: crate::lang::Lang, #(#given: impl ::core::fmt::Display),*) -> String {
                        match l {
                            #(#arms,)*
                        }
                    }
                }
            }
            Message::Plural(forms) => {
                let name = format_ident!("{key}");
                let doc = &forms["other"];
                let count = format_ident!("{COUNT}");
                let given = message_values(REFERENCE, &at, theirs).into_iter().skip(1).map(|v| format_ident!("{v}"));
                let arms = LANGUAGES.iter().zip(&each).flat_map(|(l, m)| {
                    let variant = format_ident!("{}", l.variant);
                    let Message::Plural(forms) = m else { unreachable!("checked to differ by number") };
                    let special = forms.iter().filter(|(form, _)| *form != "other").map(|(form, text)| {
                        let form = format_ident!("{}", FORMS.iter().find(|(name, _)| *name == form.as_str()).map(|(_, c)| format!("{c:?}")).unwrap());
                        let written = written(l.tag, &at, text);
                        quote! { (crate::lang::Lang::#variant, ::icu_plurals::PluralCategory::#form) => #written }
                    });
                    let other = written(l.tag, &at, &forms["other"]);
                    special.chain(std::iter::once(quote! { (crate::lang::Lang::#variant, _) => #other })).collect::<Vec<_>>()
                });
                quote! {
                    #[doc = #doc]
                    pub fn #name(l: crate::lang::Lang, #count: u64, #(#given: impl ::core::fmt::Display),*) -> String {
                        match (l, l.plural(#count)) {
                            #(#arms,)*
                        }
                    }
                }
            }
        });
    }
    root.tokens()
}

/// A text that names no value, as it reads: with each brace written twice
/// as the one it stands for.
fn unbraced(text: &str) -> String {
    text.replace("{{", "{").replace("}}", "}")
}

/// The code that writes one form of a text that differs by number: made
/// of the values it names, or as it stands where it names none.
fn written(tag: &str, at: &str, text: &str) -> TokenStream {
    match values(tag, at, text).is_empty() {
        true => {
            let text = unbraced(text);
            quote! { String::from(#text) }
        }
        false => quote! { format!(#text) },
    }
}

// 与新 build.rs 的 use 合并，见文件头
// 与新 build.rs 的 use 合并，见文件头
// 与新 build.rs 的 use 合并，见文件头
use std::process::Command;

fn run(cmd: &mut Command) {
    let out = cmd.output().expect("spawn");
    if !out.status.success() {
        panic!(
            "{:?} 失败：\n{}\n{}",
            cmd,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

fn env_any(names: &[&str], fallback: &str) -> String {
    for name in names {
        if let Ok(v) = env::var(name)
            && !v.is_empty()
        {
            return v;
        }
    }
    fallback.to_string()
}

/// 真的 libc++ 会不会被静态接上：拼音开着、而且目标带 POSIX 头（Android/Linux）。
fn links_cxx_runtime() -> bool {
    env::var_os("CARGO_FEATURE_PINYIN_INPUT").is_some() && env::var_os("CARGO_CFG_UNIX").is_some()
}

/// 拼音引擎：主机上生成词典，目标上编解码器，再把 NDK 的 C++ 运行库静态接上。
///
/// NDK 把 `libc++_static.a` 和 API 头、`libc.a`/`libm.a` 放在同一个 `lib/`
/// 目录里。那条目录一进 `link-search`，C 运行库就会先被找到，成品变成静态
/// Bionic 的动态可执行文件，跑到 `main` 之前就崩。所以只把两个 C++ 归档单独
/// 放一处，Android 的 C 运行库仍旧动态。
fn build_pinyin() {
    if !links_cxx_runtime() {
        return;
    }
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("manifest directory");
    let root = Path::new(&manifest);
    // 不做 `canonicalize`：Windows 上它给出 `\\?\` 前缀的 verbatim 路径，mingw 的
    // g++ 认不出，`..` 交给编译器自己折叠。
    let source = root.join("../../third_party/aosp-pinyin/jni");
    let native = root.join("native");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("build directory"));

    let mut files: Vec<PathBuf> = fs::read_dir(source.join("share"))
        .expect("pinyin sources")
        .map(|f| f.expect("pinyin source").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "cpp"))
        .collect();
    files.sort();

    // 词典的二进制格式里有 `size_t`，只能给 64 位小端的目标用。
    assert_eq!(env::var("CARGO_CFG_TARGET_POINTER_WIDTH").unwrap(), "64");
    assert_eq!(env::var("CARGO_CFG_TARGET_ENDIAN").unwrap(), "little");

    // 一、字典构建器编给主机，跑一遍。
    let host = env::var("HOST").expect("host triple");
    let compiler = cc::Build::new().cpp(true).host(&host).target(&host).get_compiler();
    let builder = out.join("pinyin-dictbuilder");
    let mut command = compiler.to_command();
    command
        .args(["-std=c++11", "-O2", "-w", "-D___BUILD_MODEL___"])
        .arg("-I")
        .arg(source.join("include"))
        .arg("-I")
        .arg(&native);
    for file in &files {
        command.arg(file);
    }
    command.arg(source.join("command/pinyinime_dictbuilder.cpp")).arg("-o").arg(&builder);
    // mingw 的 libstdc++ / libwinpthread 是 DLL：不静态链，构建器在没有 mingw 的
    // `PATH` 下（出包脚本自己拼的那一份）根本起不来，报出来的却只是「构建词典
    // 失败」。静态链一次，这只 exe 就不再依赖那几个 DLL。
    if host.contains("windows") {
        command.arg("-static");
    }
    run(&mut command);

    // 构建器把词典写进 cwd 的 `../../res/raw/`，所以在一层空目录里跑它。
    let cwd = out.join("jni/command");
    fs::create_dir_all(&cwd).expect("dictionary work directory");
    fs::create_dir_all(out.join("res/raw")).expect("dictionary output directory");
    let made = Command::new(&builder)
        .current_dir(&cwd)
        .arg(source.join("data/rawdict_utf16_65105_freq.txt"))
        .arg(source.join("data/valid_utf16.txt"))
        .output()
        .expect("generate the 64-bit dictionary");
    assert!(
        made.status.success(),
        "the dictionary builder failed ({:?}):\n{}\n{}",
        made.status,
        String::from_utf8_lossy(&made.stdout),
        String::from_utf8_lossy(&made.stderr)
    );
    let dictionary = out.join("res/raw/dict_pinyin.dat");
    assert!(dictionary.is_file(), "the dictionary builder wrote nothing: {}", dictionary.display());

    // 二、解码器编给目标。
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++11")
        .warnings(false)
        .include(source.join("include"))
        .include(&native);
    for file in &files {
        build.file(file);
    }
    build.file(native.join("pinyin.cpp"));
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        build.cpp_link_stdlib(None);
    }
    build.compile("skyward_pinyin");

    // 三、Android 上把 libc++ 静态接上，且只暴露这两个归档。
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        let compiler = cc::Build::new().cpp(true).get_compiler();
        let location = compiler
            .to_command()
            .arg("-print-file-name=libc++_static.a")
            .output()
            .expect("locate the NDK C++ runtime");
        assert!(location.status.success());
        let library = PathBuf::from(String::from_utf8(location.stdout).unwrap().trim());
        assert!(library.is_file(), "NDK static C++ runtime not found: {}", library.display());
        let runtime = out.join("cxx-runtime");
        fs::create_dir_all(&runtime).expect("C++ archive staging");
        for name in ["libc++_static.a", "libc++abi.a"] {
            fs::copy(library.parent().unwrap().join(name), runtime.join(name)).expect("stage the NDK C++ archive");
        }
        println!("cargo:rustc-link-search=native={}", runtime.display());
        println!("cargo:rustc-link-lib=static=c++_static");
        println!("cargo:rustc-link-lib=static=c++abi");
    }

    println!("cargo:rerun-if-changed=../../third_party/aosp-pinyin");
    println!("cargo:rerun-if-changed=native/pinyin.cpp");
    println!("cargo:rerun-if-changed=native/cutils/log.h");
}

fn build_openh264() {
    let target = env::var("TARGET").unwrap_or_default();
    if !target.starts_with("aarch64-linux-android") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let native = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR")).join("native");
    let shim = native.join("h264_shim.cpp");
    println!("cargo:rerun-if-changed={}", shim.display());
    println!("cargo:rerun-if-changed={}", native.join("aarch64-linux-android/libopenh264.a").display());

    let cxx = env_any(&["CXX_aarch64_linux_android", "CXX_aarch64-linux-android", "CXX"], "clang++");
    let ar = env_any(&["AR_aarch64_linux_android", "AR_aarch64-linux-android", "AR"], "llvm-ar");

    let obj = out.join("h264_shim.o");
    let mut cc = Command::new(&cxx);
    cc.arg(format!("--target={target}"))
        .arg("-std=c++11")
        .arg("-O2")
        .arg("-fPIC")
        .arg("-fno-rtti")
        .arg("-fno-exceptions")
        .arg(format!("-I{}", native.join("include").display()))
        .arg("-c")
        .arg(&shim)
        .arg("-o")
        .arg(&obj);
    // 真的 libc++ 已经接上时（拼音那一路），shim 里那几个桩要让位，否则重复定义。
    if links_cxx_runtime() {
        cc.arg("-DSKYWARD_HAS_CXX_RUNTIME");
    }
    run(&mut cc);

    let unpack = out.join("openh264");
    let _ = fs::remove_dir_all(&unpack);
    fs::create_dir_all(&unpack).expect("mkdir openh264");
    let mut x = Command::new(&ar);
    x.current_dir(&unpack)
        .arg("x")
        .arg(native.join("aarch64-linux-android/libopenh264.a"));
    run(&mut x);

    let mut objs: Vec<PathBuf> = fs::read_dir(&unpack)
        .expect("read openh264")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "o").unwrap_or(false))
        .collect();
    objs.sort();
    let count = objs.len();
    objs.push(obj);

    let merged = out.join("libskyward_h264.a");
    let _ = fs::remove_file(&merged);
    let mut pack = Command::new(&ar);
    pack.current_dir(&out).arg("rcs").arg(&merged).args(&objs);
    run(&mut pack);

    println!("cargo:rustc-link-search=native={}", out.display());
    // 整个归档都要进去：openh264 内部靠函数指针表互相引用（`WelsInitMeFunc`
    // 之类），纯按需拉取时 ld 只解出引用方那一个成员，被指向的 `.S.o` 就漏了。
    // 链接时 `--gc-sections` 还会把真正用不到的丢掉。
    println!("cargo:rustc-link-lib=static:+whole-archive=skyward_h264");
    println!("cargo:warning=openh264: {count} objects + the shim → libskyward_h264.a");
}


fn main() {
    // 一、按 locales/ 生成语言的代码（上游 v0.6.1 的做法）。
    main_languages();
    // 二、编 openh264 的 shim、编拼音引擎（本仓库的做法）。
    build_pinyin();
    build_openh264();
}
