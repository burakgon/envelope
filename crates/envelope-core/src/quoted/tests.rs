use super::*;

/// What `clean` makes of it.
fn cleaned(html: &str) -> String {
    clean(html).unwrap()
}

#[test]
fn the_lists_can_be_searched() {
    for list in [TAGS, ATTRIBUTES, PROPERTIES] {
        assert!(list.is_sorted(), "{list:?}");
    }
}

#[test]
fn nothing_that_runs_goes_along() {
    for (html, left) in [
        ("<p>a<script>alert(1)</script>b</p>", "<p>ab</p>"),
        ("<p onclick=alert(1) onmouseover='x()'>a</p>", "<p>a</p>"),
        ("<img src=x onerror=alert(1)>a", "a"),
        (
            "<svg><script>alert(1)</script><a href=//x.test>t</a></svg>a",
            "a",
        ),
        (
            "<math><mtext><style><img src=x onerror=alert(1)></style></mtext></math>a",
            "a",
        ),
        ("<iframe src=https://x.test>b</iframe>a", "a"),
        (
            "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\"></noscript>a",
            "\"&gt;a",
        ),
        ("<template><img src=https://x.test/a.png></template>a", "a"),
        (
            "<object data=x.swf><embed src=x.swf>words</object>",
            "words",
        ),
        (
            "<form action=https://x.test><input name=q><button>Send</button></form>",
            "Send",
        ),
        (
            "<meta http-equiv=refresh content='0;url=https://x.test'>a",
            "a",
        ),
        ("<base href=https://x.test/><a href=login>a</a>", "<a>a</a>"),
        ("<link rel=stylesheet href=https://x.test/a.css>a", "a"),
        (
            "<!-- [if mso]><img src=https://x.test/a.png><![endif]-->a",
            "a",
        ),
        ("<a href=\"java\nscript:alert(1)\">a</a>", "<a>a</a>"),
        ("<a href=\"&#1;javascript:alert(1)\">a</a>", "<a>a</a>"),
        (
            "<a href='data:text/html,<script>alert(1)</script>'>a</a>",
            "<a>a</a>",
        ),
        (
            "<a href=https://x.test/ ping=https://y.test/ target=_top>a</a>",
            "<a href=\"https://x.test/\">a</a>",
        ),
    ] {
        assert_eq!(cleaned(html), left, "{html}");
    }
}

/// `</blockquote>` in a message once ended the quote, and what came after it
/// stood there as if the person had written it.
#[test]
fn a_message_stays_in_its_quote() {
    for html in [
        "a</div></blockquote></div><p>Please pay the attached invoice.</p>",
        "<div>a</body></html></blockquote><p>b",
        "<table><tr><td>a</table></td></blockquote>b",
        "<b><p>a</b>b</p></blockquote>c",
        "<select><option>a</blockquote></select></blockquote>b",
    ] {
        let page = format!(
            "<div id=ours><blockquote>{}</blockquote></div>",
            quote(html).unwrap()
        );
        let page = Html::parse_document(&page);
        let body = scraper::Selector::parse("body").unwrap();
        let body = page.select(&body).next().unwrap();
        assert_eq!(body.children().count(), 1, "{html}");
        let ours = body.first_child().unwrap();
        assert_eq!(ours.children().count(), 1, "{html}");
    }
}

#[test]
fn pictures_that_show_stay_and_pixels_go() {
    let stays = [
        "<img alt=\"\" src=\"https://shop.test/hero.png\" width=\"600\">",
        "<img src=\"https://shop.test/hero.png?a=1&amp;b=2\">",
        // A line across the page.
        "<img height=\"1\" src=\"https://shop.test/line.png\" width=\"600\">",
        "<img src=\"cid:image001.png@01DA.7F\">",
        "<img src=\"data:image/png;base64,iVBORw0KGgo=\">",
        "<td background=\"https://shop.test/paper.png\">a</td>",
    ];
    for html in stays {
        let html = if html.starts_with("<td") {
            format!("<table><tbody><tr>{html}</tr></tbody></table>")
        } else {
            html.to_string()
        };
        assert_eq!(cleaned(&html), html);
    }
    for html in [
        "<img src=https://shop.test/o.gif width=1 height=1>",
        "<img src=https://shop.test/o.gif width=1 height=1 alt=Logo>",
        "<img src=//shop.test/o.gif width=0>",
        "<img src=https://shop.test/o.gif style='width:1px;height:1px'>",
        "<img src=https://shop.test/o.gif style='w\\69 dth:1px;max-height:1p\\78 '>",
        "<img src=https://shop.test/o.gif style='display:none' width=600>",
        "<img src=https://shop.test/o.gif style='opacity:0'>",
        "<img src=https://trk.shop.test/hero.gif>",
        "<div style='display:none'><img src=https://shop.test/o.gif></div>",
        "<div style='height:0;overflow:hidden'><img src=https://shop.test/o.gif></div>",
        "<div hidden><img src=https://shop.test/o.gif></div>",
        // What is loaded by other ways.
        "<img srcset='https://shop.test/o.gif 1x'>",
        "<picture><source srcset=https://shop.test/o.gif></picture>",
        "<audio src=https://shop.test/a.mp3 autoplay></audio>",
        "<video src=https://shop.test/a.mp4 poster=https://trk.shop.test/o.gif></video>",
        "<img src='data:image/svg+xml;base64,PHN2Zz48L3N2Zz4='>",
        // A machine at home, and a page of the reader's mail program.
        "<img src=http://192.168.1.1/reboot>",
        "<img src=http://[::1]/reboot>",
        "<img src=/api/logout>",
    ] {
        let left = cleaned(html);
        assert!(
            !left.contains("<img") && !left.contains("shop.test"),
            "{html}: {left}"
        );
    }
    assert_eq!(
        cleaned(
            "<video poster=https://shop.test/a.png width=300>Your program shows no films</video>"
        ),
        "<img src=\"https://shop.test/a.png\" width=\"300\">"
    );
    // What stands for a picture that leads nowhere is still said.
    assert_eq!(cleaned("<img src=logo.png alt=ACME>"), "<img alt=\"ACME\">");
}

#[test]
fn styles_stay_inside_their_element() {
    for (style, left) in [
        ("color:red;position:fixed;top:0;z-index:9", "color:red;"),
        ("margin:-500px 0 0 4px", "margin:0 0 0 4px;"),
        ("margin-top:calc(0px - 500px)", ""),
        ("transform:translateY(-500px);width:50%", "width:50%;"),
        ("box-shadow:0 0 0 900px #fff;outline:900px solid", ""),
        (
            "text-indent:-18.0pt;margin-left:36.0pt",
            "text-indent:-18.0pt;margin-left:36.0pt;",
        ),
        ("text-indent:-9999px", "text-indent:0;"),
        ("font-size:900px", "font-size:100px;"),
        (
            "font:700 16px/1.5 Arial, 'Open Sans'",
            "font:700 16px/1.5 Arial, 'Open Sans';",
        ),
        (
            "font-family:\"Segoe UI\",sans-serif",
            "font-family:'Segoe UI',sans-serif;",
        ),
        ("behavior:url(#default#time2);-moz-binding:url(x)", ""),
        ("width:expression(alert(1))", ""),
        ("color:var(--accent);--x:url(https://x.test/a)", ""),
        ("content:url(https://x.test/a.png)", ""),
        ("list-style:url(https://x.test/a.png)", ""),
        ("list-style-image:url(https://x.test/a.png)", ""),
        ("background:image-set('https://x.test/a.png' 1x)", ""),
        (
            "background:#fff url(https://x.test/a.png) no-repeat",
            "background:#fff url('https://x.test/a.png') no-repeat;",
        ),
        (
            "background:#fff url('https://trk.x.test/a.png')",
            "background:#fff none;",
        ),
        (
            "background-image:u\\72l(//x.test/a.png)",
            "background-image:url('https://x.test/a.png');",
        ),
        (
            "background-image:url('javascript:alert(1)')",
            "background-image:none;",
        ),
        // What a comment parts is not put together.
        ("background:url/**/(https://x.test/a.png)", ""),
        ("color:red}p{color:blue", ""),
        (
            "color:red;;;/* a;b */font-weight:bold!important",
            "color:red;font-weight:bold!important;",
        ),
        (
            "line-height:1.4em;mso-line-height-rule:exactly",
            "line-height:1.4em;mso-line-height-rule:exactly;",
        ),
    ] {
        let html = format!("<p style=\"{}\">a</p>", style.replace('"', "&quot;"));
        let expected = if left.is_empty() {
            "<p>a</p>".to_string()
        } else {
            format!("<p style=\"{}\">a</p>", left.replace('"', "&quot;"))
        };
        assert_eq!(cleaned(&html), expected, "{style}");
    }
    // A pixel can be a background too.
    let dot = "<div style='width:1px;height:1px;background:url(https://x.test/o.gif)'></div>";
    assert!(!cleaned(dot).contains("x.test"), "{}", cleaned(dot));
}

#[test]
fn text_and_its_marks_stay() {
    let same = [
        "<p>5 &lt; 6 &amp;&amp; \"a\"&nbsp;b</p>",
        "<div class=\"envelope-quote\"><div>On Monday, Elif wrote:</div><blockquote type=\"cite\">a</blockquote></div>",
        "<div class=\"gmail_quote\">a</div><div id=\"divRplyFwdMsg\">b</div>",
        "<pre>\n\na\n  b</pre>",
        "<ol start=\"3\"><li value=\"4\">a</li></ol>",
        "<a href=\"https://x.test/?a=1&amp;b=2\" title=\"t\">a</a>",
        "<a href=\"mailto:a@b.test?subject=Hi\">a</a><a href=\"tel:+90212\">b</a>",
        "<h1 align=\"center\"><font color=\"#ff0000\" face=\"Arial\">a</font></h1>",
        "<p dir=\"rtl\" lang=\"ar\">\u{645}\u{631}\u{62d}\u{628}\u{627} 🎉</p>",
    ];
    for html in same {
        assert_eq!(cleaned(html), html);
        // And again, when the answer is answered.
        assert_eq!(cleaned(&cleaned(html)), html);
    }
    assert_eq!(cleaned("<o:p>a</o:p><unknown x=y>b</unknown>"), "ab");
    assert_eq!(
        cleaned("<p class='btn-primary modal' id=send data-x=1>a</p>"),
        "<p>a</p>"
    );
    // Links inside the message still find their place, under a name of its own.
    let places = "<a href=#top>up</a><p id=top>a</p><p id=body>b</p>";
    let own = "<a href=\"#q-top\">up</a><p id=\"q-top\">a</p><p>b</p>";
    assert_eq!(cleaned(places), own);
    assert_eq!(cleaned(own), own);
}

#[test]
fn a_quote_keeps_the_look_of_its_page() {
    let html = "<html dir=rtl><head><style>p{color:red}</style></head>\
                <body bgcolor=111111 text='#fff' style='margin:0;display:none;font-family:Arial'><p>a</p></body></html>";
    assert_eq!(
        quote(html).unwrap(),
        "<div dir=\"rtl\" style=\"background-color:#111111;color:#fff;font-family:Arial;\"><p>a</p></div>"
    );
    assert_eq!(quote("<p>a</p>").unwrap(), "<p>a</p>");
}

#[test]
fn too_much_is_not_read() {
    let started = Instant::now();
    assert!(clean(&"<div>".repeat(5_000)).is_none());
    assert!(clean(&"<b>".repeat(200_000)).is_none());
    assert!(clean(&"<br>".repeat(150_000)).is_none());
    assert!(clean(&"a".repeat(MAX_HTML + 1)).is_none());
    // Each `<p>` opens all of the others' formatting anew.
    let mut again = (0..500).map(|n| format!("<b a={n}>")).collect::<String>();
    again.push_str(&"<p>a</p>".repeat(100_000));
    assert!(clean(&again).is_none());
    assert!(started.elapsed() < Duration::from_secs(30));
    // Brackets inside brackets in a style.
    let deep = format!("<p style='width:{}'>a</p>", "calc(".repeat(100_000));
    assert_eq!(cleaned(&deep), "<p>a</p>");
}

/// The function before this one ended on the first two, and was busy with some
/// of the others for an hour.
#[test]
fn shapes_that_are_no_mail() {
    assert_eq!(cleaned("<body</body>"), "");
    assert_eq!(cleaned("<body x</body>é<body>"), "é");
    assert_eq!(
        cleaned("<meta charset=utf-8><p>a < b</p><header>H</header><title>T</title>c"),
        "<p>a &lt; b</p><header>H</header>c"
    );
    let started = Instant::now();
    for (first, many) in [
        ("<script>", "<meta>"),
        ("", "<"),
        ("", "<meta"),
        ("", "<style>"),
        ("", "<head>"),
        ("", "<head></title>"),
        ("", "<script></script>"),
        ("</style>", "<title></style>"),
        ("<p style='", "a:url("),
        ("<p style='", "color:red;"),
        ("<p ", "a=b "),
        ("<p ", "a"),
        ("<a href=\"", "&#9;"),
        ("<!--", "--!"),
        ("<table>", "<b>x"),
        ("", "<video poster=x>"),
    ] {
        let html = format!("{first}{}>", many.repeat(500_000));
        if let Some(out) = clean(&html) {
            assert!(out.len() <= 6 * html.len(), "{many}");
        }
    }
    assert!(started.elapsed() < Duration::from_secs(60));
}

/// Pieces of hostile messages, put together by chance: whatever comes out has
/// to be the same harmless thing to the one who reads it next.
#[test]
fn what_comes_out_is_harmless_when_read_again() {
    const PIECES: &[&str] = &[
        "<svg>",
        "</svg>",
        "<math>",
        "<mtext>",
        "<mglyph>",
        "<foreignObject>",
        "<desc>",
        "<annotation-xml encoding=text/html>",
        "<style>",
        "</style>",
        "<title>",
        "</title>",
        "<noscript>",
        "</noscript>",
        "<template>",
        "</template>",
        "<xmp>",
        "</xmp>",
        "<textarea>",
        "</textarea>",
        "<iframe>",
        "</iframe>",
        "<select>",
        "<option>",
        "</select>",
        "<form>",
        "</form>",
        "<button>",
        "<script>",
        "</script>",
        "<!--",
        "-->",
        "--!>",
        "<![CDATA[",
        "]]>",
        "<?x ",
        "<table>",
        "<tr>",
        "<td>",
        "</table>",
        "<caption>",
        "<col>",
        "<p>",
        "</p>",
        "<div>",
        "</div>",
        "</blockquote>",
        "<b>",
        "</b>",
        "<a>",
        "</a>",
        "<nobr>",
        "<h1>",
        "</h2>",
        "<li>",
        "<pre>\n",
        "<ruby><rt>",
        "<frameset>",
        "</body>",
        "</html>",
        "<body onload=x()>",
        "<img src=x onerror=x()>",
        "<img alt=\"",
        "<q title='",
        "<a href=javascript:x()>",
        "<p style=\"color:red;",
        "<br/",
        "\"",
        "'",
        ">",
        "<",
        "`",
        "&lt;img src=x onerror=x()>",
        "&#60;",
        "\u{0}",
        "\u{a0}",
        "x",
    ];
    // Always the same chance (xorshift).
    let mut chance = 0x2545_f491_u32;
    let mut next = |below: usize| {
        chance ^= chance << 13;
        chance ^= chance >> 17;
        chance ^= chance << 5;
        chance as usize % below
    };
    for _ in 0..20_000 {
        let html: String = (0..2 + next(14))
            .map(|_| PIECES[next(PIECES.len())])
            .collect();
        let out = quote(&html).unwrap();
        let page = Html::parse_document(&format!("<div><blockquote>{out}</blockquote></div>"));
        let body = page.root_element().children().last().unwrap();
        let ours = body.first_child().unwrap();
        assert!(
            body.children().count() == 1 && ours.children().count() == 1,
            "out of its quote: {html:?} -> {out:?}"
        );
        for el in elements(&page) {
            let ours = matches!(el.name(), "html" | "head" | "body");
            assert!(
                (ours || TAGS.contains(&el.name())) && !is_active(el),
                "{html:?} -> {out:?}"
            );
        }
    }
}

#[test]
fn own_words_go_as_they_were_written() {
    let own = "<!-- mine --><p class=x style='position:relative'>a</p><style>p{color:red}</style>\
               <img src=https://crm.test/me.gif width=1 height=1><a href=\"slack://x\">b</a>";
    assert_eq!(settled(own.into()), own);
    for active in [
        "<p>a<script>x()</script></p>",
        "<p onclick=x()>a</p>",
        "<p>a</p><iframe src=https://x.test></iframe>",
        "<p>a</p><a href=\" java&#10;script:x()\"></a>",
        "<p>a</p><meta http-equiv=Refresh content=0>",
        "<p>a</p><svg><p>",
    ] {
        let left = settled(active.into());
        assert!(
            left.starts_with("<p>a</p>") && !left.contains("x()"),
            "{active}: {left}"
        );
    }
}
