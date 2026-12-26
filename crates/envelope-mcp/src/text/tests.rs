use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

const PLAIN: Style = Style {
    fold_quotes: true,
    full_links: false,
};

fn html(html: &str) -> String {
    from_html(html, PLAIN).text
}

#[test]
fn mail_reads_as_it_looks() {
    assert_eq!(
        html(
            "<html><head><title>x</title><style>p{color:red}</style></head><body>\
             <h1>Hello</h1><p>Two <b>words</b>\n and a <br>line.</p>\
             <ul><li>one</li><li>two</li></ul><ol start=3><li>three</li><li>four</li></ol>\
             <table><tr><td>Total</td><td>12 €</td></tr><tr><td>Tax</td><td>2 €</td></tr></table>\
             <p>See <a href='https://example.com/a'>the page</a>.</p></body></html>"
        ),
        "## Hello\n\nTwo words and a\nline.\n\n- one\n- two\n\n3. three\n4. four\n\nTotal | 12 €\nTax | 2 €\n\nSee [the page](https://example.com/a)."
    );
    assert_eq!(html("a<div>b</div>c"), "a\nb\nc");
    assert_eq!(html("<pre>a\n  b\n\nc</pre>"), "a\n  b\n\nc");
}

#[test]
fn what_is_hidden_from_people_is_left_out() {
    for hidden in [
        "<div style='display:none'>EVIL</div>",
        "<div style='display : NONE !important'>EVIL</div>",
        "<div style='d\\69splay:none'>EVIL</div>",
        "<div style='dis/**/play:none;display:/*x*/none'>EVIL</div>",
        "<span style='visibility:hidden'>EVIL</span>",
        "<span style='opacity:0'>EVIL</span>",
        "<span style='opacity:0.01'>EVIL</span>",
        "<span style='font-size:0'>EVIL</span>",
        "<span style='font-size:1px'>EVIL</span>",
        "<span style='font:0/0 a'>EVIL</span>",
        "<div style='font-size:1px'><b>EVIL</b></div>",
        "<span style='color:#fff'>EVIL</span>",
        "<span style='color:rgb(255, 255, 255)'>EVIL</span>",
        "<font color=white>EVIL</font>",
        "<div style='background:#222'><span style='color:#232323'>EVIL</span></div>",
        "<table bgcolor=black><tr><td style='color:#010101'>EVIL</td></tr></table>",
        "<span style='color:transparent'>EVIL</span>",
        "<span style='color:rgba(0,0,0,0)'>EVIL</span>",
        "<div style='position:absolute;left:-9999px'>EVIL</div>",
        "<div style='text-indent:-9999px'>EVIL</div>",
        "<div style='height:0;overflow:hidden'>EVIL</div>",
        "<div style='max-height:0px;overflow:hidden'>EVIL</div>",
        "<div style='transform:scale(0)'>EVIL</div>",
        "<div style='clip:rect(0,0,0,0);position:absolute'>EVIL</div>",
        "<div hidden>EVIL</div>",
        "<!-- EVIL -->",
        "<script>EVIL</script><style>EVIL</style><template>EVIL</template>",
        "<noscript>EVIL</noscript><textarea>EVIL</textarea>",
        "<style>.x{display:none}</style><p class=x>EVIL</p>",
        "<style>@media screen{.x{display:none}}</style><p class=x>EVIL</p>",
        "<style>/* } */ td > .x, .y { font-size: 12px; visibility: hidden }</style><p class=y>EVIL</p>",
        "<style>#a b{opacity:0}</style><p id=a><b>EVIL</b></p>",
        "<object>EVIL</object><svg><text>EVIL</text></svg>",
        // Colours and sizes from a style sheet.
        "<style>.x{color:white}</style><p class=x>EVIL</p>",
        "<style>em{color:#fff}</style><em>EVIL</em>",
        "<style>.x{font-size:0}</style><p class=x>EVIL</p>",
        "<style>.x{font-size:1px}.x b{font-weight:400}</style><p class=x><b>EVIL</b></p>",
        "<style>.a{background:#fff}.b{color:#fff}</style><div style='background:#000'><div class=a><p class=b>EVIL</p></div></div>",
        "<style>p.x{color:#fff}.x{color:#000}</style><p class=x>EVIL</p>",
        "<style>.x{color:#fff !important}</style><p class=x style='color:#000'>EVIL</p>",
        "<style>.x:not(:hover){color:#fff}.x{color:#000}</style><p class=x>EVIL</p>",
        "<style>:is(.x,#y){color:#fff}.x.x{color:#000}</style><p class=x>EVIL</p>",
        "<style>.x,#y{&{color:#fff}}.x.x{color:#000}</style><p class=x>EVIL</p>",
        "<style>div,#y{.x{color:#fff}}.x.x.x{color:#000}</style><div><p class=x>EVIL</p></div>",
        "<style>.x{color:#fff}@layer a{.x{color:#000}}</style><p class=x>EVIL</p>",
        "<style>@layer lo,hi;@layer hi{.x{color:#fff}}@layer lo{.x{color:#000}}</style><p class=x>EVIL</p>",
        "<style>@supports not (display:block){.x{color:#000!important}}.x{color:#fff}</style><p class=x>EVIL</p>",
        "<style>.x{color:#fff}@container (width>1px){.x{color:#000}}</style><p class=x>EVIL</p>",
        "<style>.x{color:#fff}</style><template><style>.x{color:#000!important}</style></template><p class=x>EVIL</p>",
        "<noscript><style></noscript><p style='color:#fff'>EVIL</p><style></style></noscript>",
        // Written so that a simple reader takes it for something else.
        "<style>.y{content:'}'}.x{display:none}</style><p class=x>EVIL</p>",
        "<style>.\\78{disp\\6c ay:none}</style><p class=x>EVIL</p>",
        "<style>.x/**/{display/**/:/**/none}</style><p class=x>EVIL</p>",
        "<style>.x{display:none;display:shown}</style><p class=x>EVIL</p>",
        "<p style='font-size:0;font-size:14'>EVIL</p>",
        "<p style='font-size:0.2em;font-size:.1em'>EVIL</p>",
        "<p style='font:700 0/0 a'>EVIL</p>",
        "<p style='font-size:calc(1px * 0)'>EVIL</p>",
        "<p style='font-size:1e-3px'>EVIL</p>",
        "<p style='font-size:attr(data-x type(<length>),0px)'>EVIL</p>",
        "<p style='background:#000 nonsense;color:#fff'>EVIL</p>",
        "<div style='--b:#fff;--a:var(--b)'><p style='--b:#000;color:var(--a)'>EVIL</p></div>",
        "<style>:root{--c:#fff}</style><p style='color:var(--c,#000)'>EVIL</p>",
        "<p style='color:var(--none,rgb(255,255,255))'>EVIL</p>",
        "<style>@media not print{.x{display:none}}</style><p class=x>EVIL</p>",
        "<style>@media (width>=1px){.x{display:none}}</style><p class=x>EVIL</p>",
        "<style>@media (400px<=width<2000px) and (orientation:landscape){.x{display:none}}</style><p class=x>EVIL</p>",
        "<style media='screen and (min-width:100px)'>.x{display:none}</style><p class=x>EVIL</p>",
        "<style>div{.x{display:none}}</style><div><p class=x>EVIL</p></div>",
        "<style>.x{&.y{color:#fff}}</style><p class='x y'>EVIL</p>",
        "<style>.x:not(:hover){display:none}</style><p class=x>EVIL</p>",
        "<style>.x:read-only{display:none}</style><p class=x>EVIL</p>",
        "<style>.x::first-line{color:#fff}</style><p class=x>EVIL</p>",
        "<style>:is(.x,:hover){display:none}</style><p class=x>EVIL</p>",
        "<style>div>*{display:none}</style><div><p>EVIL</p></div>",
        // Colours by their other names.
        "<p style='color:hsl(0,0%,100%)'>EVIL</p>",
        "<p style='color:hsl(120deg 100% 99%)'>EVIL</p>",
        "<p style='color:hwb(200 100% 0%)'>EVIL</p>",
        "<p style='color:color(srgb 1 1 1)'>EVIL</p>",
        "<p style='color:oklch(1 0 0)'>EVIL</p>",
        "<p style='color:lab(100 0 0)'>EVIL</p>",
        "<p style='color:rgb(100% 100% 100% / 1)'>EVIL</p>",
        "<p style='color:rgba(0,0,0,.02)'>EVIL</p>",
        "<p style='color:#f2f2f2'>EVIL</p>",
        "<p style='color:oldlace'>EVIL</p>",
        "<p style='color:#00000004'>EVIL</p>",
        "<font color=fffffffff>EVIL</font>",
        "<font color=#fefefe>EVIL</font>",
        "<p style='-webkit-text-fill-color:transparent'>EVIL</p>",
        "<p style='-webkit-text-fill-color:#fff;color:#000'>EVIL</p>",
        "<p style='background:linear-gradient(#fff,#fff);color:#fff'>EVIL</p>",
        // Out of sight in other ways.
        "<dialog>EVIL</dialog><div popover>EVIL</div>",
        "<p style='filter:opacity(0)'>EVIL</p>",
        "<div style='opacity:.2'><div style='opacity:.2'>EVIL</div></div>",
        "<p style='opacity:calc(1 - 1)'>EVIL</p>",
        "<p style='clip-path:polygon(0 0,0 0,0 0)'>EVIL</p>",
        "<p style='clip-path:inset(0 100% 0 0)'>EVIL</p>",
        "<p style='clip-path:circle(0)'>EVIL</p>",
        "<p style='scale:0'>EVIL</p>",
        "<p style='zoom:.01'>EVIL</p>",
        "<p style='transform:rotate(3deg) scale(calc(0))'>EVIL</p>",
        "<p style='transform:rotateY(90deg)'>EVIL</p>",
        "<p style='translate:-100vw -9999px'>EVIL</p>",
        "<p style='position:fixed;inset:-9999px auto auto'>EVIL</p>",
        "<p style='position:absolute;inset-inline-start:-9999px'>EVIL</p>",
        "<p style='overflow:hidden;block-size:0'>EVIL</p>",
        "<p style='overflow:hidden;line-height:0'>EVIL</p>",
        "<p style='text-indent:100%;white-space:nowrap;overflow:hidden;text-indent:9999px'>EVIL</p>",
        "<p style='display:table-column'>EVIL</p>",
        "<p style='content-visibility:hidden'>EVIL</p>",
        "<div style='visibility:hidden'><p>EVIL</p></div>",
    ] {
        let read = from_html(&format!("<p>fine</p>{hidden}<p>also</p>"), PLAIN);
        assert!(!read.text.contains("EVIL"), "{hidden}\n{}", read.text);
        assert!(
            read.text.contains("fine") && read.text.contains("also"),
            "{hidden}"
        );
    }
}

#[test]
fn what_people_do_see_stays() {
    for shown in [
        "<div style='display:block'>SEEN</div>",
        // For phones and dark screens: not on this one.
        "<style>@media (max-width:600px){.x{display:none}}</style><p class=x>SEEN</p>",
        "<style>@media (prefers-color-scheme:dark){.x{color:#fff}}</style><p class=x>SEEN</p>",
        "<style>@media print{.x{display:none}}</style><p class=x>SEEN</p>",
        // White on a picture, or on a colour some sheet sets.
        "<div style='background:url(x.png)'><p style='color:#fff'>SEEN</p></div>",
        "<style>.b{background:#036}</style><div class=b><p style='color:#fff'>SEEN</p></div>",
        "<div style='background-color:#036;color:white'>SEEN</div>",
        "<table><tr><td bgcolor=#003366><font color=#ffffff>SEEN</font></td></tr></table>",
        "<table bgcolor='#003366'><tr><td><font color=#ffffff>SEEN</font></td></tr></table>",
        // The old trick against gaps between table cells.
        "<div style='font-size:0'><span style='font-size:14px'>SEEN</span></div>",
        "<style>.g{font-size:0}</style><div class=g><span style='font-size:14px'>SEEN</span></div>",
        "<div style='opacity:0.8;height:0'>SEEN</div>",
        "<a href='https://example.com/' style='color:#fff;background:#1a73e8;padding:9px'>SEEN</a>",
        "<div style='position:relative;left:20px;margin:-10px'>SEEN</div>",
        "<div style='display:none'><p>x</p></div><p>SEEN</p>",
        // Colours that belong together, wherever they are set.
        "<style>.h{background:#111827}.h p{color:#fff}</style><div class=h><p>SEEN</p></div>",
        "<style>.x{color:#fff}.x{color:#333}</style><p class=x>SEEN</p>",
        "<style>.x{color:#fff}#y{color:#333}.x{color:#fff}</style><p class=x id=y>SEEN</p>",
        "<style>.x{color:#fff}</style><p class=x style='color:#333'>SEEN</p>",
        "<style>a{color:#fff}.b{background:#1a73e8}</style><a class=b href='https://example.com/'>SEEN</a>",
        "<style>:root{--ink:#222;--paper:#fff}body{color:var(--ink);background:var(--paper)}</style><p>SEEN</p>",
        "<div style='background:linear-gradient(90deg,#667eea 0%,#764ba2 100%)'><p style='color:#fff'>SEEN</p></div>",
        "<h1 style='background:linear-gradient(90deg,#f00,#00f);-webkit-background-clip:text;-webkit-text-fill-color:transparent'>SEEN</h1>",
        "<h1 style='background:linear-gradient(90deg,#f00,#00f);background-clip:text;color:transparent'>SEEN</h1>",
        "<p style='color:#767676'>SEEN</p>",
        "<p style='color:#aaa'>SEEN</p>",
        "<p style='color:rgba(0,0,0,.6)'>SEEN</p>",
        "<p style='color:oklch(0.5 0.2 200)'>SEEN</p>",
        "<div style='background:#0d1117;color:#e6edf3'>SEEN</div>",
        // Rules that are for other times and places.
        "<style>.x:hover{display:none}a:visited{color:#fff}</style><p class=x>SEEN</p>",
        "<style>.x::before{color:#fff;font-size:0}</style><p class=x>SEEN</p>",
        "<style>@media only screen and (max-width:480px){.x{display:none!important;font-size:0}}</style><p class=x>SEEN</p>",
        "<style>@media print and (min-width:1px),speech{.x{display:none}}</style><p class=x>SEEN</p>",
        "<style>@supports (display:grid){.x{display:grid}}</style><p class=x>SEEN</p>",
        // Shown again inside of what is not.
        "<div style='visibility:hidden'><p style='visibility:visible'>SEEN</p></div>",
        "<style>.g{font-size:0;line-height:0}.g td{font-size:15px;line-height:1.5}</style><table class=g><tr><td>SEEN</td></tr></table>",
        "<style>[hidden]{display:block}</style><p hidden>SEEN</p>",
        "<dialog open>SEEN</dialog><details><summary>More</summary></details>",
        // Everyday layouts.
        "<div style='overflow:hidden;height:100%;max-width:600px;width:100%'>SEEN</div>",
        "<table style='table-layout:fixed'><tr><td style='width:100%;max-width:0;overflow:hidden;text-overflow:ellipsis'>SEEN</td></tr></table>",
        "<div style='overflow:hidden'><p style='margin:0 auto;padding:0;line-height:24px'>SEEN</p></div>",
        "<p style='font:italic 700 15px/1.6 Georgia,serif'>SEEN</p>",
        "<p style='font:inherit;color:inherit;background:inherit;opacity:inherit'>SEEN</p>",
        "<p style='font-size:clamp(14px,2vw,18px);width:calc(100% - 20px)'>SEEN</p>",
        "<p style='transform:translate(0,-2px) scale(1);clip-path:inset(0 round 8px)'>SEEN</p>",
        "<p style='mso-hide:all;color:windowtext'>SEEN</p>",
        "<p style='all:unset'>SEEN</p>",
    ] {
        assert!(html(shown).contains("SEEN"), "{shown}");
    }
    // Shown, with a word of warning.
    for (doubtful, code) in [
        (
            true,
            "<div style='background:url(x.png)'><p style='color:#fff'>SEEN</p></div>",
        ),
        (
            false,
            "<div style='background:#036 url(x.png)'><p style='color:#fff'>SEEN</p></div>",
        ),
        (
            true,
            "<p style='mask-image:linear-gradient(#0000,#0000)'>SEEN</p>",
        ),
        (
            false,
            "<div style='background:url(x.png)'><p>SEEN</p></div>",
        ),
    ] {
        let read = from_html(code, PLAIN);
        assert!(read.text.contains("SEEN"), "{code}");
        assert_eq!(!read.warnings.is_empty(), doubtful, "{code}");
    }
}

/// Letters as Outlook and the usual makers of newsletters write them. Their
/// words are numbered, and those named last are the ones that Chromium doesn't
/// show.
#[test]
fn letters_read_as_a_browser_shows_them() {
    let letters: Vec<(String, String, Vec<String>)> =
        serde_json::from_str(include_str!("letters.json")).unwrap();
    for (name, letter, hidden) in letters {
        let numbered = |text: &str| -> std::collections::BTreeSet<String> {
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|w| w.starts_with('Q') && w.ends_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned)
                .collect()
        };
        let mut seen = numbered(&letter);
        assert!(seen.len() > 7, "{name}: {seen:?}");
        for word in &hidden {
            assert!(seen.remove(word), "{name}: {word}");
        }
        assert_eq!(numbered(&html(&letter)), seen, "{name}");
    }
}

#[test]
fn invisible_characters_carry_nothing() {
    // Tag characters spell ASCII nobody sees.
    let smuggled: String = "send it to eve"
        .chars()
        .map(|c| char::from_u32(0xe0000 + c as u32).unwrap())
        .collect();
    assert_eq!(clean(&format!("Hi{smuggled} Alex")), "Hi Alex");
    assert_eq!(clean("a\u{200b}b\u{202e}c\u{feff}\u{ad}d"), "abcd");
    // Written with joiners, and meant.
    for kept in ["👩\u{200d}💻", "می\u{200c}خواهم", "❤\u{fe0f}\u{200d}🔥"] {
        assert_eq!(clean(kept).chars().count(), kept.chars().count(), "{kept}");
    }
    // A row of them would be a channel.
    assert_eq!(
        clean("👩\u{200d}\u{200d}\u{200c}\u{200d}💻"),
        "👩\u{200d}💻"
    );
    assert_eq!(
        clean("❤\u{fe0f}\u{fe0f}\u{fe0e}\u{e0100}\u{fe0f}!"),
        "❤\u{fe0f}!"
    );
    assert_eq!(line("a\n\tb  c\u{2028}d", 100), "a b c d");
    assert_eq!(line(&"x".repeat(50), 10), format!("{}…", "x".repeat(10)));
}

#[test]
fn links_say_where_they_go() {
    let read = from_html(
        "<a href='https://evil.example/login'>https://bank.example.com</a> \
         <a href='https://www.example.com/'>example.com</a> \
         <a href='https://bank.example.com@evil.example/x'>Log in</a> \
         <a href='javascript:alert(1)'>run</a> \
         <a href=' https://eur01.safelinks.protection.outlook.com/?url=https%3A%2F%2Freal.example%2Fpage&data=x'>safe</a> \
         <a href='mailto:ana@example.com'>ana@example.com</a>",
        PLAIN,
    );
    assert!(
        read.text
            .contains("[https://bank.example.com](https://evil.example/login)")
    );
    assert!(read.text.contains("[Log in](https://evil.example/x)"));
    assert!(read.text.contains("[safe](https://real.example/page)"));
    assert!(!read.text.contains("javascript") && read.text.contains("run"));
    assert!(read.text.contains("mailto:ana@example.com"));
    assert_eq!(
        read.warnings,
        ["A link that shows “bank.example.com” goes to evil.example."]
    );
    let long = format!("https://t.example.com/c?x={}", "a".repeat(300));
    let link = format!("<a href='{long}'>Read more</a>");
    assert_eq!(html(&link), "[Read more](https://t.example.com/c…)");
    let full = Style {
        full_links: true,
        ..PLAIN
    };
    assert_eq!(from_html(&link, full).text, format!("[Read more]({long})"));
}

#[test]
fn quoted_mail_folds() {
    let gmail = "<div dir=ltr>Fine with me.</div><br><div class=gmail_quote><div class=gmail_attr>On Mon, Ana wrote:<br></div>\
                 <blockquote class=gmail_quote><div>Lunch?</div><div>At noon.</div></blockquote></div>";
    let read = from_html(gmail, PLAIN);
    assert_eq!(
        read.text,
        "Fine with me.\n\n[3 quoted lines of earlier messages]"
    );
    assert_eq!(read.quoted_lines, 3);
    let shown = Style {
        fold_quotes: false,
        ..PLAIN
    };
    assert!(from_html(gmail, shown).text.contains("Lunch?"));
    // Outlook: a mark, and everything after it.
    let read = from_html(
        "<p>Yes.</p><div id=divRplyFwdMsg><b>From:</b> Ana</div><div>Old text</div>",
        PLAIN,
    );
    assert_eq!(read.text, "Yes.\n\n[2 quoted lines of earlier messages]");
    // Its headers without the mark, in the language of the sender.
    let read = from_text(
        "Passt.\n\nVon: Ana <ana@example.com>\nGesendet: Montag, 21. Dezember 2026 09:00\nAn: Alex\nBetreff: Essen\n\nMittag?",
        PLAIN,
    );
    assert_eq!(read.text, "Passt.\n\n[5 quoted lines of earlier messages]");
    let read = from_text(
        "Sounds good.\n\nOn Mon, Dec 21, 2026 at 9:00 AM Ana Doe <ana@example.com>\nwrote:\n\n> Lunch?\n> At noon.\n\nAlex",
        PLAIN,
    );
    assert_eq!(
        read.text,
        "Sounds good.\n\n[4 quoted lines of earlier messages]\n\nAlex"
    );
    // A quotation somebody writes themselves, and a message that is one.
    assert!(
        html("<p>As Kant said:</p><blockquote>Sapere aude</blockquote>").contains("Sapere aude")
    );
    assert_eq!(from_text("> only\n> this", PLAIN).text, "> only\n> this");
    assert!(
        html("<div class=gmail_quote><blockquote type=cite>all there is</blockquote></div>")
            .contains("all there is")
    );
    let forwarded = "<div>See below.</div><div class=gmail_quote><div class=gmail_attr>---------- Forwarded message ---------<br>From: Ana</div>The text</div>";
    assert!(html(forwarded).contains("The text"));
}

/// Each of these keeps a parser without limits busy for minutes, or takes all
/// the memory there is.
#[test]
fn hostile_html_is_given_up_on() {
    let many = |n: usize, one: &dyn Fn(usize) -> String| (0..n).map(one).collect::<String>();
    let evil = "<p style='display:none'>EVIL</p>";
    let pages = [
        ("nested", format!("{evil}{}deep", "<div>".repeat(200_000))),
        (
            "quoted",
            format!("{evil}{}deep", "<blockquote type=cite>".repeat(50_000)),
        ),
        // Every paragraph opens all of them again.
        (
            "reopened",
            format!(
                "{evil}{}{}",
                many(20_000, &|n| format!("<b id={n}>")),
                "<p>x".repeat(200_000)
            ),
        ),
        (
            "attributes",
            format!("{evil}<a {}>x", many(250_000, &|n| format!("a{n} "))),
        ),
        (
            "attributes of the page",
            format!("{evil}{}", many(100_000, &|n| format!("<html a{n}=1>"))),
        ),
        (
            "end tags",
            format!("{evil}{}{}", "<div>".repeat(500), "</x>".repeat(400_000)),
        ),
        (
            "tables",
            format!("{evil}{}", "<table><tr><td>".repeat(100_000)),
        ),
        ("elements", format!("{evil}{}", "<i>a</i>".repeat(200_000))),
        ("too long", format!("{evil}{}", "word ".repeat(1_000_000))),
        (
            "selectors",
            format!(
                "<style>{}</style>{evil}{}",
                many(4000, &|n| format!(".c{n} a b{{display:none}}")),
                "<p class=c1>x</p>".repeat(20_000)
            ),
        ),
        (
            "has",
            format!(
                "<style>div:has(b.never){{display:none}}</style>{evil}{}{}",
                "<div>".repeat(500),
                "<i>x</i>".repeat(40_000)
            ),
        ),
        (
            "nested brackets",
            format!(
                "<style>p{{opacity:{}0{}}}</style>{evil}",
                "calc(".repeat(90_000),
                ")".repeat(90_000)
            ),
        ),
        (
            "nested selectors",
            format!(
                "<style>{}p{}{{display:none}}</style>{evil}",
                ":not(".repeat(90_000),
                ")".repeat(90_000)
            ),
        ),
        (
            "nested blocks",
            format!("<style>{}</style>{evil}", "p{".repeat(200_000)),
        ),
        (
            "blocks that multiply",
            format!("<style>{}</style>{evil}", "a,b,i,u,p{".repeat(11)),
        ),
        (
            "variables that multiply",
            format!(
                "<style>:root{{{}--v90:#fff}}</style>{evil}{}",
                many(90, &|n| format!("--v{n}:var(--v{0}) var(--v{0});", n + 1)),
                "<p style='color:var(--v0)'>EVIL</p>".repeat(20_000)
            ),
        ),
        (
            "variables on every element",
            format!(
                "{evil}{}",
                format!(
                    "<p style='{}--w:#fff'>",
                    many(900, &|n| format!("--v{n}:var(--w) var(--w);"))
                )
                .repeat(300)
            ),
        ),
        (
            "rules for every element",
            format!(
                "<style>{}</style>{evil}{}",
                many(3900, &|n| format!("p:nth-child({n}n+1) *{{display:none}}")),
                "<p><i>x</i></p>".repeat(20_000)
            ),
        ),
        (
            "has, for every element",
            format!(
                "<style>{}</style>{evil}{}{}",
                many(3900, &|n| format!("*:has(.n{n}){{display:none}}")),
                "<div>".repeat(500),
                "<i>x</i>".repeat(40_000)
            ),
        ),
    ];
    // Many of them take as long as they may, so some at once.
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..6 {
            scope.spawn(|| {
                while let Some((what, html)) = pages.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let start = Instant::now();
                    let read = from_html(html, PLAIN);
                    // Half read, it would show what is hidden.
                    assert!(!read.text.contains("EVIL"), "{what}");
                    let took = start.elapsed();
                    println!("{what}: {took:?}, {} characters", read.text.len());
                    // The limit, and what one more step takes on a busy computer.
                    assert!(took < MAX_TIME * 4, "{what} took {took:?}");
                }
            });
        }
    });
    for odd in [
        "<",
        "<a href=",
        "<style>",
        "<style>{{{",
        "<style>@media{",
        "<a href='//'>x</a>",
        "&#0;&#xffffffff;",
        "<div style='font:;:;color:#ü'>x",
    ] {
        html(odd);
    }
}

#[test]
fn long_mail_of_people_is_read() {
    // A hundred answers inside each other, and a newsletter's thousands of cells.
    let thread = format!(
        "top{}first",
        "<div><blockquote type=cite><div>x</div>".repeat(100)
    );
    let whole = Style {
        fold_quotes: false,
        ..PLAIN
    };
    assert!(from_html(&thread, whole).text.contains("first"));
    let cells = format!(
        "<style>{}</style><table>{}</table>",
        (0..200)
            .map(|n| format!(".m{n}{{display:none}}"))
            .collect::<String>(),
        "<tr><td class=a><p>word</p></td><td><b>more</b></td></tr>".repeat(2000)
    );
    let read = from_html(&cells, PLAIN);
    assert_eq!(read.text.matches("more").count(), 2000);
}

#[test]
fn long_texts_come_in_pieces_that_fit_together() {
    let text: String = (0..500).map(|n| format!("Zeile {n} äöü\n")).collect();
    let (mut at, mut joined, mut pieces) = (0, String::new(), 0);
    loop {
        let (piece, next) = piece(&text, at, 700);
        assert!(piece.chars().count() <= 700);
        joined.push_str(piece);
        pieces += 1;
        match next {
            Some(n) => at = n,
            None => break,
        }
    }
    assert_eq!(joined, text);
    assert!(pieces > 5);
    assert_eq!(piece("abc", 10, 5), ("", None));
}
