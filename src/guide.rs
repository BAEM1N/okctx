//! The same field definitions are published as Markdown and embedded in the CLI.
use super::*;
use serde_json::json;

#[derive(clap::Args)]
pub(crate) struct Args {
    /// Language for field guidance. The original guide defaults to Korean.
    #[arg(long, value_enum, default_value = "ko")]
    lang: agent::Language,
    /// Exact field key, e.g. description or generated.by
    #[arg(long)]
    field: Option<String>,
    /// Return field types, required conditions and guidance in JSON
    #[arg(long)]
    json: bool,
}

fn schema(name: &str) -> (&'static str, &'static str) {
    match name {
        "type" => ("string", "always"),
        "tags" => ("string[]", "optional"),
        "generated.by" => ("actor", "generated"),
        "generated.at" => ("timestamp", "generated"),
        "verified[].by" => ("actor", "verified[]"),
        "verified[].at" => ("timestamp", "verified[]"),
        "sources[].resource" => ("string", "sources[]"),
        "sources[].author" => ("actor", "optional"),
        "sources[].last_modified" | "stale_after" => ("timestamp", "optional"),
        "x-okctx-created" => ("date", "optional"),
        "x-okctx-version" => ("semver", "optional"),
        "x-okctx-inputs" => ("map", "optional"),
        _ => ("string", "optional"),
    }
}

pub(crate) fn run(args: Args) -> Result<()> {
    let (lang, text) = match args.lang {
        agent::Language::En => ("en", include_str!("../GUIDE.en.md")),
        agent::Language::Ko => ("ko", include_str!("../GUIDE.md")),
    };
    if !args.json && args.field.is_none() {
        print!("{text}");
        return Ok(());
    }
    let mut fields = Vec::new();
    for (name, description) in text
        .lines()
        .filter_map(|line| line.strip_prefix("- ")?.split_once(" | "))
    {
        if args.field.as_deref().is_some_and(|field| field != name) {
            continue;
        }
        if !args.json {
            println!("{name} | {description}");
            return Ok(());
        }
        let (value, required) = schema(name);
        fields.push(json!({"name":name,"type":value,"required":required,"guidance":description}));
    }
    ensure!(
        !fields.is_empty(),
        "unknown field, list exact keys with okctx guide --json"
    );
    println!("{}", json!({"okf":"0.3","lang":lang,"fields":fields}));
    Ok(())
}
