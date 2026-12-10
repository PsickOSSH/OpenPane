//! `tf!` : comme `format!`, dans la langue choisie. Les traductions viennent de
//! `lang/translations.tsv` ; le compilateur vérifie ainsi les `{…}` de chaque langue.

use std::collections::HashMap;
use std::sync::OnceLock;

use proc_macro::{TokenStream, TokenTree};

/// Texte français (tel qu'écrit dans le code) → les autres langues.
fn table() -> &'static HashMap<String, Vec<String>> {
    static TABLE: OnceLock<HashMap<String, Vec<String>>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let text = std::fs::read_to_string(format!("{root}/lang/translations.tsv")).expect("lang/translations.tsv");
        text.lines()
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| {
                let mut parts = l.split('\t').map(String::from);
                Some((parts.next()?, parts.collect()))
            })
            .collect()
    })
}

#[proc_macro]
pub fn tf(input: TokenStream) -> TokenStream {
    let mut tokens = input.into_iter();
    let Some(TokenTree::Literal(french)) = tokens.next() else {
        return "::core::compile_error!(\"tf! attend un texte entre guillemets\")".parse().unwrap();
    };
    let rest: TokenStream = tokens.collect();
    let source = french.to_string();
    let body = source.trim_start_matches('"').strip_suffix('"').unwrap_or("");

    let call = |literal: proc_macro::Literal| format!("::std::format!({literal} {rest})");
    let plain = call(french.clone());
    let Some(others) = table().get(body) else {
        return respan(plain.parse().unwrap(), french.span());
    };
    let mut code = String::from("match crate::i18n::index() {");
    for (i, text) in others.iter().enumerate() {
        let literal: proc_macro::Literal = format!("\"{text}\"").parse().expect("traduction mal écrite");
        code += &format!("{} => {},", i + 1, call(literal));
    }
    code += &format!("_ => {plain}, }}");
    respan(code.parse().unwrap(), french.span())
}

/// Les noms cités dans le texte (`{name}`) désignent les variables de l'appelant.
fn respan(stream: TokenStream, span: proc_macro::Span) -> TokenStream {
    stream
        .into_iter()
        .map(|mut token| {
            if let TokenTree::Group(group) = &token {
                token = TokenTree::Group(proc_macro::Group::new(group.delimiter(), respan(group.stream(), span)));
            }
            token.set_span(span);
            token
        })
        .collect()
}
