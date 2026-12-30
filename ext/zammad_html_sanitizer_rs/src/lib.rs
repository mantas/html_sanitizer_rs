//! Ruby bindings: `ZammadHtmlSanitizerRs::Sanitizer`.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use html_sanitizer::{Config, Host, Limits, Policy, Stop, StrictOptions};
use magnus::{
    Error, ExceptionClass, Module, Object, RHash, RModule, RString, Ruby, Value, function, method,
    prelude::*,
};

#[magnus::wrap(class = "ZammadHtmlSanitizerRs::Sanitizer", free_immediately, size)]
struct Sanitizer {
    config: Config,
}

/// The application's side of the sanitizer: an object answering `utf8_encode(string)`
/// and `sanitize_attachment_disposition(url)`. The first error it raises is kept, to
/// be raised again once the sanitizer has unwound.
struct RubyHost<'a> {
    ruby: &'a Ruby,
    hooks: Value,
    error: Option<Error>,
}

impl RubyHost<'_> {
    fn call(&mut self, method: &str, argument: RString) -> Option<String> {
        match self.hooks.funcall::<_, _, String>(method, (argument,)) {
            Ok(result) => Some(result),
            Err(error) => {
                self.error.get_or_insert(error);
                None
            }
        }
    }
}

impl Host for RubyHost<'_> {
    fn utf8_encode(&mut self, bytes: &[u8]) -> Option<String> {
        self.call("utf8_encode", self.ruby.str_from_slice(bytes))
    }

    fn attachment_disposition(&mut self, url: &str) -> Option<String> {
        self.call("sanitize_attachment_disposition", self.ruby.str_new(url))
    }
}

fn list(ruby: &Ruby, policy: RHash, key: &str) -> Result<Vec<String>, Error> {
    policy.fetch(ruby.to_symbol(key))
}

fn lists(ruby: &Ruby, policy: RHash, key: &str) -> Result<HashMap<String, Vec<String>>, Error> {
    policy.fetch(ruby.to_symbol(key))
}

/// The input as a string slice, or `None` if it is not valid UTF-8 tagged as UTF-8:
/// anything else Nokogiri transcodes on its own terms.
fn utf8(ruby: &Ruby, string: RString) -> Option<String> {
    if string.enc_get() != ruby.utf8_encindex() {
        return None;
    }
    // The bytes are copied before any Ruby code can run and change the string.
    let bytes = unsafe { string.as_slice() };
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

fn deadline(timeout: Option<f64>) -> Option<Instant> {
    timeout.map(|seconds| Instant::now() + Duration::from_secs_f64(seconds.max(0.0)))
}

impl Sanitizer {
    fn new(ruby: &Ruby, policy: RHash) -> Result<Self, Error> {
        let policy = Policy {
            tags_remove_content: list(ruby, policy, "tags_remove_content")?,
            tags_quote_content: list(ruby, policy, "tags_quote_content")?,
            tags_allowlist: list(ruby, policy, "tags_allowlist")?,
            attributes_allowlist_all: list(ruby, policy, "attributes_allowlist_all")?,
            attributes_allowlist: lists(ruby, policy, "attributes_allowlist")?,
            css_properties_allowlist: lists(ruby, policy, "css_properties_allowlist")?,
            css_values_blocklist: lists(ruby, policy, "css_values_blocklist")?,
            css_background_functions: list(ruby, policy, "css_background_functions")?,
            classes_allowlist: list(ruby, policy, "classes_allowlist")?,
            attributes_2_css: list(ruby, policy, "attributes_2_css")?,
            allowed_api_paths: list(ruby, policy, "allowed_api_paths")?,
            linkable_url_schemes: list(ruby, policy, "linkable_url_schemes")?,
            remove_empty_nodes: list(ruby, policy, "remove_empty_nodes")?,
            remove_empty_last_nodes: list(ruby, policy, "remove_empty_last_nodes")?,
        };

        let config =
            Config::new(policy).map_err(|error| Error::new(ruby.exception_arg_error(), error.0))?;
        Ok(Self { config })
    }

    /// Turns the end of a run into what Ruby gets: the fallback reason as a Symbol,
    /// `Timeout::Error`, or the error a hook raised.
    fn stopped(ruby: &Ruby, host: RubyHost<'_>, stop: Stop) -> Result<Value, Error> {
        match stop {
            Stop::Fallback(reason) => Ok(ruby.to_symbol(reason.as_str()).as_value()),
            Stop::Timeout => {
                let timeout: RModule = ruby.class_object().const_get("Timeout")?;
                let error: ExceptionClass = timeout.const_get("Error")?;
                Err(Error::new(error, "execution expired"))
            }
            Stop::Host => Err(host.error.unwrap_or_else(|| {
                Error::new(ruby.exception_runtime_error(), "sanitizer hook failed")
            })),
        }
    }

    // Positional on purpose: the Ruby wrapper is the only caller, and it calls this for every mail.
    #[allow(clippy::too_many_arguments)]
    fn strict(
        ruby: &Ruby,
        rb_self: &Self,
        html: RString,
        hooks: Value,
        external: bool,
        no_images: bool,
        web_app_url_prefix: String,
        timeout: Option<f64>,
        max_tree_depth: usize,
        max_attributes: usize,
    ) -> Result<Value, Error> {
        let Some(html) = utf8(ruby, html) else {
            return Ok(ruby.to_symbol("invalid_encoding").as_value());
        };

        let mut host = RubyHost {
            ruby,
            hooks,
            error: None,
        };
        let options = StrictOptions {
            external,
            no_images,
            web_app_url_prefix: &web_app_url_prefix,
            deadline: deadline(timeout),
            limits: Limits {
                max_tree_depth,
                max_attributes,
            },
        };

        match html_sanitizer::strict(&rb_self.config, &mut host, &html, &options) {
            Ok(result) => {
                let array = ruby.ary_new_capa(2);
                array.push(ruby.str_new(&result.html))?;
                array.push(result.remote_content_removed)?;
                Ok(array.as_value())
            }
            Err(stop) => Self::stopped(ruby, host, stop),
        }
    }

    fn cleanup(
        ruby: &Ruby,
        rb_self: &Self,
        html: RString,
        hooks: Value,
        timeout: Option<f64>,
        max_tree_depth: usize,
        max_attributes: usize,
    ) -> Result<Value, Error> {
        let Some(html) = utf8(ruby, html) else {
            return Ok(ruby.to_symbol("invalid_encoding").as_value());
        };

        let mut host = RubyHost {
            ruby,
            hooks,
            error: None,
        };
        let limits = Limits {
            max_tree_depth,
            max_attributes,
        };
        match html_sanitizer::cleanup(&rb_self.config, &mut host, &html, deadline(timeout), limits)
        {
            Ok(result) => Ok(ruby.str_new(&result).as_value()),
            Err(stop) => Self::stopped(ruby, host, stop),
        }
    }

    /// A single step of the pipelines, for comparing it with its Ruby counterpart.
    #[allow(clippy::too_many_arguments)]
    fn stage(
        ruby: &Ruby,
        rb_self: &Self,
        name: String,
        html: RString,
        hooks: Value,
        external: bool,
        no_images: bool,
        web_app_url_prefix: String,
    ) -> Result<Value, Error> {
        let Some(html) = utf8(ruby, html) else {
            return Ok(ruby.to_symbol("invalid_encoding").as_value());
        };

        let mut host = RubyHost {
            ruby,
            hooks,
            error: None,
        };
        let options = StrictOptions {
            external,
            no_images,
            web_app_url_prefix: &web_app_url_prefix,
            deadline: None,
            limits: Limits::default(),
        };

        match html_sanitizer::stage(&rb_self.config, &mut host, &name, &html, &options) {
            Ok(Some(result)) => Ok(ruby.str_new(&result).as_value()),
            Ok(None) => Err(Error::new(
                ruby.exception_arg_error(),
                format!("unknown stage: {name}"),
            )),
            Err(stop) => Self::stopped(ruby, host, stop),
        }
    }
}

#[magnus::init]
fn init(ruby: &Ruby) -> Result<(), Error> {
    let module = ruby.define_module("ZammadHtmlSanitizerRs")?;
    module.const_set(
        "LINKABLE_URL_RUBY_SOURCE",
        ruby.str_new(html_sanitizer::config::LINKABLE_URL_RUBY_SOURCE),
    )?;

    let class = module.define_class("Sanitizer", ruby.class_object())?;
    class.define_singleton_method("new", function!(Sanitizer::new, 1))?;
    class.define_method("strict", method!(Sanitizer::strict, 8))?;
    class.define_method("cleanup", method!(Sanitizer::cleanup, 5))?;
    class.define_method("stage", method!(Sanitizer::stage, 6))?;
    Ok(())
}
