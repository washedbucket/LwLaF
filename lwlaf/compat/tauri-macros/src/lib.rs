//! `#[tauri::command]` and `generate_handler!`, written against the token stream alone. A command keeps its
//! function and gains a wrapper beside it, `__lwlaf_cmd_<name>`, which reads the arguments by name and lets each
//! parameter's type decide how.

use proc_macro::{Delimiter, TokenStream, TokenTree};

fn is(tree: &TokenTree, c: char) -> bool {
    matches!(tree, TokenTree::Punct(p) if p.as_char() == c)
}

/// The pieces between commas that are not inside `<...>`; brackets are already nested by the token stream.
fn split(stream: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut parts = vec![Vec::new()];
    let (mut depth, mut dash) = (0i32, false);
    for tree in stream {
        if is(&tree, '<') {
            depth += 1;
        } else if is(&tree, '>') && !dash {
            depth -= 1;
        }
        dash = is(&tree, '-');
        if depth == 0 && is(&tree, ',') {
            parts.push(Vec::new());
        } else if let Some(part) = parts.last_mut() {
            part.push(tree);
        }
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// `file_path` is `filePath` to the frontend.
fn camel(name: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in name.trim_start_matches("r#").trim_matches('_').chars() {
        if c == '_' {
            upper = true;
        } else {
            out.push(if upper { c.to_ascii_uppercase() } else { c });
            upper = false;
        }
    }
    out
}

fn error(message: &str) -> TokenStream {
    format!("::core::compile_error!({message:?});").parse().unwrap_or_default()
}

/// A generic command is one over the runtime (`fn f<R: Runtime>(app: AppHandle<R>)`): the number of its type
/// parameters, and where its parameter list is.
fn generics(trees: &[TokenTree], from: usize) -> (usize, usize) {
    if !trees.get(from).is_some_and(|t| is(t, '<')) {
        return (0, from);
    }
    let (mut depth, mut dash, mut types, mut first, mut lifetime) = (0, false, 0, false, false);
    for (i, tree) in trees.iter().enumerate().skip(from) {
        if is(tree, '<') {
            depth += 1;
            first = depth == 1;
        } else if is(tree, '>') && !dash {
            depth -= 1;
            if depth == 0 {
                return (types, i + 1);
            }
        } else if depth == 1 && is(tree, ',') {
            (first, lifetime) = (true, false);
        } else if first {
            if is(tree, '\'') {
                lifetime = true;
            } else {
                types += usize::from(!lifetime);
                first = false;
            }
        }
        dash = is(tree, '-');
    }
    (types, trees.len())
}

#[proc_macro_attribute]
pub fn command(attribute: TokenStream, item: TokenStream) -> TokenStream {
    let snake = attribute.to_string().contains("snake_case");
    let trees: Vec<TokenTree> = item.clone().into_iter().collect();
    let Some(at) = trees.iter().position(|t| matches!(t, TokenTree::Ident(i) if i.to_string() == "fn")) else {
        return error("#[tauri::command] goes on a function");
    };
    let head = &trees[..at];
    let is_async = head.iter().any(|t| matches!(t, TokenTree::Ident(i) if i.to_string() == "async"));
    let visibility = match head.iter().position(|t| matches!(t, TokenTree::Ident(i) if i.to_string() == "pub")) {
        Some(i) => match head.get(i + 1) {
            Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => format!("pub{g}"),
            _ => "pub".into(),
        },
        None => String::new(),
    };
    let Some(TokenTree::Ident(name)) = trees.get(at + 1) else { return error("a command needs a name") };
    let name = name.to_string();
    let (types, open) = generics(&trees, at + 2);
    let Some(TokenTree::Group(params)) = trees.get(open) else { return error("a command needs its parameters") };

    let mut arguments = Vec::new();
    for param in split(params.stream()) {
        // The pattern ends at the first `:`; the parameter's name is the last word before it.
        let colon = param.iter().position(|t| is(t, ':')).unwrap_or(0);
        let Some(word) = param[..colon].iter().rev().find_map(|t| match t {
            TokenTree::Ident(i) => Some(i.to_string()),
            _ => None,
        }) else {
            return error("each parameter of a command needs a name");
        };
        let key = if snake { word.trim_start_matches("r#").to_string() } else { camel(&word) };
        arguments.push(format!("::tauri::ipc::CommandArg::from_invoke(invoke, {key:?})?"));
    }
    let runtimes = if types == 0 { String::new() } else { format!("::<{}>", vec!["::tauri::Wry"; types].join(", ")) };
    let mut call = format!("{name}{runtimes}({})", arguments.join(", "));
    if is_async {
        call = format!("::tauri::async_runtime::block_on({call})");
    }
    let plain = name.trim_start_matches("r#");
    let wrapper = format!(
        "#[doc(hidden)] #[allow(unused_variables)] {visibility} fn __lwlaf_cmd_{plain}<'a>(invoke: &::tauri::ipc::Invoke<'a>) \
         -> ::core::result::Result<::tauri::ipc::Value, ::std::string::String> {{ \
             #[allow(unused_imports)] use ::tauri::ipc::{{ViaResult as _, ViaValue as _}}; \
             let answer = {call}; \
             (&::tauri::ipc::Reply::new(answer)).reply() \
         }}"
    );
    let mut out = item;
    out.extend(wrapper.parse::<TokenStream>().unwrap_or_else(|_| error("the command's signature is not understood")));
    out
}

/// The context: where the project is, and its icon when it has the usual one.
#[proc_macro]
pub fn generate_context(_: TokenStream) -> TokenStream {
    let folder = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let icon =
        ["icons/32x32.png", "icons/icon.png"].into_iter().find(|i| std::path::Path::new(&folder).join(i).is_file());
    let icon = match icon {
        Some(icon) => format!(
            "::core::option::Option::Some(::core::include_bytes!(::core::concat!(::core::env!(\"CARGO_MANIFEST_DIR\"), \"/{icon}\")))"
        ),
        None => "::core::option::Option::None".into(),
    };
    format!("::tauri::Context {{ dir: ::core::env!(\"CARGO_MANIFEST_DIR\"), icon: {icon} }}")
        .parse()
        .unwrap_or_default()
}

#[proc_macro]
pub fn generate_handler(input: TokenStream) -> TokenStream {
    let mut entries = String::new();
    for path in split(input) {
        let Some(TokenTree::Ident(last)) = path.last() else { return error("generate_handler! takes command paths") };
        let name = last.to_string();
        let plain = name.trim_start_matches("r#");
        let before: TokenStream = path[..path.len() - 1].iter().cloned().collect();
        entries.push_str(&format!("({plain:?}, {before} __lwlaf_cmd_{plain} as ::tauri::ipc::Command), "));
    }
    // `a :: b ::` prints with spaces, which parses the same.
    format!("::tauri::ipc::Handlers(::std::vec![{entries}])")
        .parse()
        .unwrap_or_else(|_| error("generate_handler! takes command paths"))
}
