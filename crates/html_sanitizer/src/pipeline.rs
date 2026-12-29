//! The two entry points, each a literal transcription of its Ruby counterpart.

use std::sync::LazyLock;
use std::time::Instant;

use regex::Regex;

use crate::dom::{Dom, NodeId};
use crate::parse::{Context, Limits, parse_fragment};
use crate::scrub::link::Link;
use crate::scrub::wipe::Wipe;
use crate::scrub::{self, Run};
use crate::serialize::serialize_children;
use crate::{Config, Host, Stop};

pub struct StrictOptions<'a> {
    /// The message came from outside, so links without a protocol get one.
    pub external: bool,
    pub no_images: bool,
    /// The lowercased URL prefix of the web app, e.g. `https://zammad.example.com/#`.
    pub web_app_url_prefix: &'a str,
    pub deadline: Option<Instant>,
    pub limits: Limits,
}

pub struct StrictResult {
    pub html: String,
    pub remote_content_removed: bool,
}

/// `HtmlSanitizer::Strict#run_sanitization`
pub fn strict(
    config: &Config,
    host: &mut dyn Host,
    html: &str,
    options: &StrictOptions<'_>,
) -> Result<StrictResult, Stop> {
    let mut run = Run::new(config, host, options.deadline, options.limits);
    run.check_deadline()?;

    let mut dom = Dom::new();
    let root = parse_fragment(&mut dom, html, &Context::BODY, &run.limits)?;
    scrub::tag_remove(&mut run, &mut dom, root, &|config, name| {
        config.tags_remove_content.contains(name)
    })?;
    scrub::quote_content(&mut run, &mut dom, root)?;
    if options.no_images {
        scrub::tag_remove(&mut run, &mut dom, root, &|_, name| name == "img")?;
    }

    let mut wipe = Wipe::default();
    let (mut dom, root) = scrub_until_unchanged(
        &mut run,
        serialize_children(&dom, root),
        |run, dom, root| wipe.scrub(run, dom, root),
    )?;

    let link = Link {
        external: options.external,
        web_app_url_prefix: options.web_app_url_prefix,
    };
    link.scrub(&mut run, &mut dom, root)?;

    Ok(StrictResult {
        html: serialize_children(&dom, root),
        remote_content_removed: wipe.remote_content_removed,
    })
}

/// `HtmlSanitizer::Cleanup#run_sanitization`
pub fn cleanup(
    config: &Config,
    host: &mut dyn Host,
    html: &str,
    deadline: Option<Instant>,
    limits: Limits,
) -> Result<String, Stop> {
    let mut run = Run::new(config, host, deadline, limits);
    run.check_deadline()?;

    let (mut dom, root) = scrub_until_unchanged(
        &mut run,
        clean_string(html),
        scrub::remove_last_empty_node::scrub,
    )?;
    scrub::cleanup::scrub(&mut run, &mut dom, root)?;

    Ok(serialize_children(&dom, root))
}

/// Scrubs until the HTML no longer changes, since parsing scrubbed HTML again can create new nodes.
/// Returns the document of the last pass, so a following scrubber can run on it without another parse.
fn scrub_until_unchanged<F>(
    run: &mut Run<'_>,
    mut string: String,
    mut scrub: F,
) -> Result<(Dom, NodeId), Stop>
where
    F: FnMut(&mut Run<'_>, &mut Dom, NodeId) -> Result<(), Stop>,
{
    loop {
        run.check_deadline()?;

        let mut dom = Dom::new();
        let root = parse_fragment(&mut dom, &string, &Context::BODY, &run.limits)?;
        scrub(run, &mut dom, root)?;

        let html = serialize_children(&dom, root);
        if html == string {
            return Ok((dom, root));
        }
        string = html;
    }
}

// `[[:word:]]` in Ruby: letters, marks, decimal numbers and connector punctuation.
static NAMESPACED_TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"</?[\p{L}\p{M}\p{Nd}\p{Pc}]:[\p{L}\p{M}\p{Nd}\p{Pc}]>").expect("valid pattern")
});
static LINE_BREAK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n\r|\r\r\n|\r\n|\n").expect("valid pattern"));
static LINE_BREAKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\n\n\n+").expect("valid pattern"));

/// `HtmlSanitizer::Cleanup#clean_string`
fn clean_string(input: &str) -> String {
    let output = NAMESPACED_TAG.replace_all(input, "");
    let output = output.replace('\t', "");
    let output = LINE_BREAK.replace_all(&output, "\n");
    LINE_BREAKS.replace_all(&output, "\n\n").into_owned()
}

/// A single step of the pipelines on its own, for comparing it with its Ruby counterpart.
/// Returns `None` for an unknown stage.
pub fn stage(
    config: &Config,
    host: &mut dyn Host,
    name: &str,
    html: &str,
    options: &StrictOptions<'_>,
) -> Result<Option<String>, Stop> {
    if name == "clean_string" {
        return Ok(Some(clean_string(html)));
    }

    let mut run = Run::new(config, host, options.deadline, options.limits);
    let mut dom = Dom::new();
    let root = parse_fragment(&mut dom, html, &Context::BODY, &run.limits)?;

    match name {
        "roundtrip" => {}
        "tag_remove" => {
            scrub::tag_remove(&mut run, &mut dom, root, &|config, name| {
                config.tags_remove_content.contains(name)
            })?;
            scrub::quote_content(&mut run, &mut dom, root)?;
            if options.no_images {
                scrub::tag_remove(&mut run, &mut dom, root, &|_, name| name == "img")?;
            }
        }
        "wipe" => Wipe::default().scrub(&mut run, &mut dom, root)?,
        "link" => Link {
            external: options.external,
            web_app_url_prefix: options.web_app_url_prefix,
        }
        .scrub(&mut run, &mut dom, root)?,
        "remove_last_empty_node" => scrub::remove_last_empty_node::scrub(&mut run, &mut dom, root)?,
        "cleanup_scrub" => scrub::cleanup::scrub(&mut run, &mut dom, root)?,
        _ => return Ok(None),
    }

    Ok(Some(serialize_children(&dom, root)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_strings() {
        assert_eq!(
            clean_string("a<o:p>b</o:p>c<oo:p>\td\r\n\r\n\n\re\rf"),
            "abc<oo:p>d\n\ne\rf"
        );
    }
}
