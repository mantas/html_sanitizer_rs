use html_sanitizer::Fallback;
use html_sanitizer::dom::Dom;
use html_sanitizer::parse::{Context, Limits, parse_fragment};
use html_sanitizer::serialize::serialize_children;

fn roundtrip(html: &str) -> String {
    let mut dom = Dom::new();
    let root = parse_fragment(&mut dom, html, &Context::BODY, &Limits::default()).expect("parsed");
    serialize_children(&dom, root)
}

#[test]
fn serializes_what_it_parsed() {
    assert_eq!(roundtrip("<p>hello</p>"), "<p>hello</p>");
    assert_eq!(roundtrip("a<b>c<i>d</b>e</i>"), "a<b>c<i>d</i></b><i>e</i>");
    assert_eq!(
        roundtrip("<p>a<table><tr><td>b"),
        "<p>a</p><table><tbody><tr><td>b</td></tr></tbody></table>"
    );
    assert_eq!(
        roundtrip("<table>x<tr>y</table>"),
        "xy<table><tbody><tr></tr></tbody></table>"
    );
    assert_eq!(roundtrip("\u{FEFF}a\0b\r\nc\rd"), "ab\nc\nd");
    assert_eq!(
        roundtrip("&nbsp;&lt;<a title='\"<>&'>"),
        "&nbsp;&lt;<a title=\"&quot;&lt;&gt;&amp;\"></a>"
    );
    assert_eq!(
        roundtrip("<pre>\n\nx</pre><br><img src=x><!-- c -->"),
        "<pre>\nx</pre><br><img src=\"x\"><!-- c -->"
    );
}

fn fallback(html: &str) -> Option<Fallback> {
    parse_fragment(&mut Dom::new(), html, &Context::BODY, &Limits::default()).err()
}

#[test]
fn keeps_what_follows_a_script() {
    assert_eq!(
        roundtrip("<script></script>\u{FEFF}a"),
        "<script></script>\u{FEFF}a"
    );
}

#[test]
fn declines_what_nokogiri_parses_differently() {
    assert_eq!(fallback("<svg></svg>"), Some(Fallback::ForeignContent));
    assert_eq!(fallback("<template>a</template>"), Some(Fallback::Template));
    assert_eq!(
        fallback("<s><main></s>"),
        Some(Fallback::UnsupportedElement)
    );
    assert_eq!(
        fallback("<select><option>a</select>"),
        Some(Fallback::UnsupportedElement)
    );
    assert_eq!(fallback(&"<div>".repeat(395)), Some(Fallback::TooDeep));
    assert_eq!(fallback(&"<div>".repeat(380)), None);
}

#[test]
fn keeps_the_repeated_attributes_nokogiri_keeps() {
    let names: Vec<String> = (0..16).map(|i| format!("a{i}")).collect();
    let many = names.join(" ");
    let parsed = names
        .iter()
        .map(|name| format!("{name}=\"\""))
        .collect::<Vec<_>>()
        .join(" ");

    assert_eq!(roundtrip("<p a=1 b a=2>"), "<p a=\"1\" b=\"\"></p>");
    assert_eq!(
        roundtrip("<p a-long-name=1 a-long-name=2>"),
        "<p a-long-name=\"1\"></p>"
    );

    // From 16 attributes on, Nokogiri keeps some of the repeated ones.
    assert_eq!(
        roundtrip(&format!("<p {many} href=1 href=2>")),
        format!("<p {parsed} href=\"1\"></p>")
    );
    assert_eq!(
        roundtrip(&format!("<p {many} a-long-name=1 a-long-name=2>")),
        format!("<p {parsed} a-long-name=\"1\" a-long-name=\"2\"></p>")
    );

    assert_eq!(
        roundtrip(&format!("<p {many} datetime=1 datetime=2>")),
        format!("<p {parsed} datetime=\"1\" datetime=\"2\"></p>")
    );
    assert_eq!(
        roundtrip(&format!("<p {many} sortable=1 sortable=2>")),
        format!("<p {parsed} sortable=\"1\"></p>")
    );
}

#[test]
fn reads_a_tag_with_repeated_attributes_from_its_source() {
    let names: Vec<String> = (0..16).map(|i| format!("a{i}")).collect();
    let many = names.join(" ");
    let parsed = names
        .iter()
        .map(|name| format!("{name}=\"\""))
        .collect::<Vec<_>>()
        .join(" ");

    assert_eq!(
        roundtrip(&format!(
            "é</><p {many} a-long-name=1 A-LONG-NAME = \"2 >&amp;\"/>y<br>"
        )),
        format!("é<p {parsed} a-long-name=\"1\" a-long-name=\"2 &gt;&amp;\">y<br></p>")
    );
}

#[test]
fn declines_repeated_attributes_it_cannot_tell() {
    let many = (0..16)
        .map(|i| format!("a{i}"))
        .collect::<Vec<_>>()
        .join(" ");

    // The tree builder and Nokogiri compare the attributes of formatting elements differently.
    assert_eq!(
        fallback(&format!("<b {many} a-long-name=1 a-long-name=2>")),
        Some(Fallback::TooManyAttributes)
    );
    assert_eq!(
        fallback(&format!(
            "<p {many} a-long-name=1 a-long-name=2 a-long-name=3 datetime=4 datetime=5>"
        )),
        Some(Fallback::TooManyAttributes)
    );
    assert_eq!(fallback(&format!("<p {many} a-long-name>")), None);
}

#[test]
fn parses_on_after_an_encoding_declaration_and_a_script() {
    assert_eq!(
        roundtrip("<meta charset=\"utf-8\"><p>a</p><script>b</script><p>c</p>"),
        "<meta charset=\"utf-8\"><p>a</p><script>b</script><p>c</p>"
    );
    assert_eq!(
        roundtrip(
            "<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\"><div>a</div>"
        ),
        "<meta http-equiv=\"Content-Type\" content=\"text/html; charset=UTF-8\"><div>a</div>"
    );
}

#[test]
fn parses_in_pieces() {
    let html = format!("{}<p title=\"é\">ü&amp;</p>", "é<b>x</b>\r\n".repeat(700));
    let expected = format!("{}<p title=\"é\">ü&amp;</p>", "é<b>x</b>\n".repeat(700));

    assert_eq!(roundtrip(&html), expected);
}

#[test]
fn declines_deep_nesting_early() {
    assert_eq!(fallback(&"<div>".repeat(50_000)), Some(Fallback::TooDeep));
}
