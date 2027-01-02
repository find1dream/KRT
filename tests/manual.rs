//! The manual has to agree with the program, and its languages with each other.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use krt::config::Config;

const LANGUAGES: [&str; 3] = ["", "zh-CN", "ja"];

fn manual() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/manual")
}

fn pages(language: &str) -> Vec<(PathBuf, String)> {
    let files = fs::read_dir(manual().join(language)).expect("the language exists");
    let mut pages: Vec<_> = files
        .map(|file| file.expect("readable").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "md"))
        .map(|path| (path.clone(), fs::read_to_string(path).expect("text")))
        .collect();
    pages.sort();
    pages
}

/// The examples in this language of code.
fn examples<'a>(page: &'a str, code: &str) -> Vec<&'a str> {
    let start = format!("```{code}\n");
    let parts = page.split(start.as_str()).skip(1);
    parts
        .map(|part| part.split("```").next().unwrap_or_default())
        .collect()
}

/// Where GitHub puts a heading.
fn anchor(heading: &str) -> String {
    let kept = heading
        .chars()
        .filter(|c| c.is_alphanumeric() || " -_".contains(*c));
    kept.collect::<String>()
        .trim()
        .to_lowercase()
        .replace(' ', "-")
}

#[test]
fn examples_are_valid() {
    let mut count = 0;
    for language in LANGUAGES {
        for (path, page) in pages(language) {
            for example in examples(&page, "toml") {
                count += 1;
                if let Err(error) = Config::parse(example, &path) {
                    panic!("{error}\n{example}");
                }
            }
        }
    }
    assert!(count >= 30, "{count}");
}

#[test]
fn defaults_are_right() {
    for language in LANGUAGES {
        let path = manual().join(language).join("settings.md");
        let page = fs::read_to_string(&path).unwrap();
        let mut file = String::new();
        for line in page.lines() {
            if let Some(section) = line.strip_prefix("## `[") {
                file += &format!("[{}]\n", section.trim_end_matches("]`"));
            }
            let mut columns = line.split('|').map(str::trim).skip(1);
            let (Some(names), Some(values)) = (columns.next(), columns.next()) else {
                continue;
            };
            let names = names.split('`').skip(1).step_by(2);
            let values = values.split('`').skip(1).step_by(2);
            for (name, value) in names.zip(values) {
                file += &format!("{name} = {value}\n");
            }
        }
        assert!(file.lines().count() > 20, "{file}");
        let config = Config::parse(&file, &path).unwrap();
        assert_eq!(config, Config::default(), "{language}: {file}");
    }
}

#[test]
fn all_languages_have_the_same_examples() {
    let codes = ["toml", "sh", "kdl"];
    let strip = |example: &str| -> Vec<String> {
        let lines = example.lines();
        lines
            .map(|line| line.split(" # ").next().unwrap().trim_end().into())
            .collect()
    };
    let outline = |language| -> Vec<_> {
        let pages = pages(language).into_iter();
        pages
            .map(|(path, page)| {
                let examples = codes.map(|code| {
                    let examples = examples(&page, code).into_iter();
                    examples.map(strip).collect::<Vec<_>>()
                });
                let headings = page.matches("\n## ").count();
                let rows = page.matches("\n|").count();
                (
                    path.file_name().unwrap().to_owned(),
                    examples,
                    headings,
                    rows,
                )
            })
            .collect()
    };
    for language in &LANGUAGES[1..] {
        assert_eq!(outline(""), outline(language), "{language}");
    }
}

#[test]
fn links_lead_somewhere() {
    for language in LANGUAGES {
        for (path, page) in pages(language) {
            for link in page.split("](").skip(1) {
                let link = link.split(')').next().unwrap();
                if link.starts_with("https://") {
                    continue;
                }
                let (file, heading) = link.split_once('#').unwrap_or((link, ""));
                let target = path.parent().unwrap().join(file);
                let text = fs::read_to_string(&target)
                    .unwrap_or_else(|_| panic!("{}: {link}", path.display()));
                let anchors: BTreeSet<_> = text
                    .lines()
                    .filter(|line| line.starts_with('#'))
                    .map(|line| anchor(line.trim_start_matches('#').trim()))
                    .collect();
                assert!(
                    heading.is_empty() || anchors.contains(heading),
                    "{}: {link}",
                    path.display()
                );
            }
        }
    }
}
