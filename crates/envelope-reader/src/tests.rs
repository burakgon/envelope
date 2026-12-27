//! Documents made for what is asked of them.

use std::io::Write as _;

use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::{Parts, Piece, Place, Unreadable, read};

fn whole(data: Vec<u8>) -> Piece {
    read(data, Place::default(), 100_000).expect("a document that can be read")
}

fn text(data: Vec<u8>) -> String {
    whole(data).text
}

fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut out = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, what) in files {
        out.start_file(*name, SimpleFileOptions::default()).unwrap();
        out.write_all(what.as_bytes()).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// A PDF of these pages: what is drawn on each, with Helvetica as `/F`, and
/// what else its dictionary has.
fn pdf(pages: &[(&str, &str)]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len())
        .map(|n| format!("{} 0 R", 4 + 2 * n))
        .collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!(
            "<</Type/Pages/Count {}/Kids[{}]>>",
            pages.len(),
            kids.join(" ")
        ),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
    ];
    for (n, (drawn, more)) in pages.iter().enumerate() {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 800]/Contents {} 0 R/Resources<</Font<</F 3 0 R>>/XObject<</I {} 0 R>>>>{more}>>",
            5 + 2 * n,
            4 + 2 * pages.len(),
        ));
        objects.push(format!(
            "<</Length {}>>stream\n{drawn}\nendstream",
            drawn.len()
        ));
    }
    objects.push(
        "<</Type/XObject/Subtype/Image/Width 1/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray/Length 1>>stream\nz\nendstream".to_string(),
    );
    let mut out = "%PDF-1.7\n".to_string();
    let mut at = Vec::new();
    for (n, object) in objects.iter().enumerate() {
        at.push(out.len());
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    let table = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objects.len() + 1
    ));
    for at in at {
        out.push_str(&format!("{at:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{table}\n%%EOF\n",
        objects.len() + 1
    ));
    out.into_bytes()
}

/// Text at a place of the page, counted from its lower left corner.
fn at(x: i32, y: i32, text: &str) -> String {
    format!("BT /F 10 Tf {x} {y} Td ({text}) Tj ET\n")
}

#[test]
fn lines_of_a_pdf_page_are_put_together() {
    let page = "BT /F 12 Tf 72 700 Td (Dear) Tj 30 0 Td (Ms Doe,) Tj 0 -14 Td (we agree.) Tj ET\n\
                BT /F 12 Tf 72 600 Td [(Kern) 80 (ed) -600 (words)] TJ ET\n\
                BT /F 12 Tf 72 500 Td (x) Tj /F 7 Tf 6 5 Td (2) Tj /F 12 Tf 6 -5 Td (= 4) Tj ET";
    let piece = whole(pdf(&[(page, ""), (&at(72, 700, "Page two"), "")]));
    assert_eq!(
        piece.text,
        "[Page 1]\nDear Ms Doe,\nwe agree.\n\nKerned words\n\nx2 = 4\n\n[Page 2]\nPage two"
    );
    assert_eq!((piece.parts, piece.count), (Parts::Pages, 2));
    assert_eq!(piece.next, None);
}

#[test]
fn a_table_drawn_by_columns_is_read_by_rows_and_columns_of_text_are_not() {
    let mut table = String::new();
    for (x, column) in [
        (50, ["Item", "Paper", "Pens", "Ink"]),
        (250, ["Count", "10", "20", "30"]),
        (400, ["Price", "1.50", "2.50", "3.50"]),
    ] {
        for (n, cell) in column.iter().enumerate() {
            table.push_str(&at(x, 700 - 20 * n as i32, cell));
        }
    }
    let read = text(pdf(&[(&table, "")]));
    assert_eq!(
        read,
        "[Page 1]\nItem  Count  Price\n\nPaper  10  1.50\n\nPens  20  2.50\n\nInk  30  3.50"
    );

    let mut columns = String::new();
    for (x, name) in [(50, "left"), (320, "right")] {
        for n in 0..6 {
            let line = format!("Line {n} of the {name} column of this page");
            columns.push_str(&at(x, 700 - 12 * n, &line));
        }
    }
    let read = text(pdf(&[(&columns, "")]));
    assert!(
        read.contains("Line 0 of the left column of this page\nLine 1 of the left"),
        "{read}"
    );
}

#[test]
fn what_nobody_sees_on_a_page_is_left_out_and_counted() {
    let mut page = at(72, 700, "Seen");
    page.push_str(&format!("1 1 1 rg {} 0 0 0 rg\n", at(72, 680, "WHITE")));
    page.push_str(&at(72, 660, "UNDER"));
    page.push_str("0.9 0.9 0.9 rg 60 650 200 25 re f 0 0 0 rg\n");
    page.push_str(&at(-300, 640, "BESIDE"));
    page.push_str(&format!(
        "BT 3 Tr ET {} BT 0 Tr ET\n",
        at(72, 620, "NOTHING")
    ));
    page.push_str("BT /F 0.4 Tf 72 600 Td (SPECK) Tj ET\n");
    page.push_str("q 0 0 50 50 re W n\n");
    page.push_str(&at(72, 580, "CUT"));
    page.push_str("Q\n");
    page.push_str(&format!(
        "0 0 0.4 rg 60 540 300 30 re f 1 1 1 rg {}",
        at(72, 550, "White on blue")
    ));
    let piece = whole(pdf(&[(&page, "")]));
    assert_eq!(piece.text, "[Page 1]\nSeen\n\nWhite on blue");
    let hidden = ["WHITE", "UNDER", "BESIDE", "NOTHING", "SPECK", "CUT"];
    assert_eq!(piece.seen.hidden, hidden.concat().len());
}

#[test]
fn scans_are_said_to_be_pictures_and_their_recognized_text_is_read() {
    let picture = "q 600 0 0 800 0 0 cm /I Do Q\n";
    let recognized = format!("BT 3 Tr ET {}{picture}", at(72, 700, "Read by a program"));
    let mut pages = vec![(picture, ""); 3];
    pages.push((&recognized, ""));
    let piece = whole(pdf(&pages));
    assert_eq!(
        piece.text,
        "[Pages 1 to 3: pictures without text]\n\n[Page 4]\nRead by a program"
    );
    assert_eq!(piece.seen.pictures, 3);
    assert!(piece.seen.recognized);
    assert_eq!(piece.seen.hidden, 0);
}

#[test]
fn forms_and_notes_of_a_pdf_are_read() {
    let page = format!(
        "{}{}{}",
        at(72, 700, "Name:"),
        at(72, 680, "Town:"),
        at(72, 640, "Signed below.")
    );
    let more = "/Annots[\
        <</Type/Annot/Subtype/Widget/FT/Tx/V(Jane Doe)/Rect[110 697 300 711]>>\
        <</Type/Annot/Subtype/Widget/FT/Ch/V<FEFF0130007A006D00690072>/Rect[110 677 300 691]>>\
        <</Type/Annot/Subtype/Text/T(Bob)/Contents(Is this right?)/Rect[400 600 420 620]>>\
        <</Type/Annot/Subtype/Text/F 2/T(Bob)/Contents(Not shown)/Rect[400 600 420 620]>>]";
    let piece = whole(pdf(&[(&page, more)]));
    assert_eq!(
        piece.text,
        "[Page 1]\nName: Jane Doe\n\nTown:  İzmir\n\nSigned below.\n\n[note by Bob: Is this right?]"
    );
    assert!(piece.seen.changes);
}

const RELATIONS: &str = r#"<Relationships xmlns="r"><Relationship Id="rId1" Type="http://o/relationships/officeDocument" Target="WHERE"/></Relationships>"#;

/// A Word document with this in it, and the other files it has.
fn word(body: &str, others: &[(&str, &str, &str)]) -> Vec<u8> {
    // As Word on the web calls it.
    let root = RELATIONS.replace("WHERE", "word/document2.xml");
    let relations: String = others
        .iter()
        .enumerate()
        .map(|(n, (kind, name, _))| {
            format!(
                r#"<Relationship Id="r{n}" Type="http://o/relationships/{kind}" Target="{name}"/>"#
            )
        })
        .collect();
    let relations = format!("<Relationships>{relations}</Relationships>");
    let document = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#
    );
    let mut files = vec![
        ("_rels/.rels", root.as_str()),
        ("word/document2.xml", &document),
        ("word/_rels/document2.xml.rels", &relations),
    ];
    let names: Vec<String> = others
        .iter()
        .map(|(_, name, _)| format!("word/{name}"))
        .collect();
    for (name, (_, _, what)) in names.iter().zip(others) {
        files.push((name, what));
    }
    archive(&files)
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn a_contract_in_word_is_read_with_its_numbers_changes_and_remarks() {
    let styles = r#"<w:styles>
        <w:style w:styleId="Baslik1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr></w:style>
        <w:style w:styleId="Own"><w:name w:val="Clause"/><w:basedOn w:val="Baslik1"/></w:style></w:styles>"#;
    let numbers = r#"<w:numbering>
        <w:abstractNum w:abstractNumId="3">
          <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>
          <w:lvl w:ilvl="1"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1.%2"/></w:lvl>
          <w:lvl w:ilvl="2"><w:start w:val="1"/><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="(%3)"/></w:lvl>
        </w:abstractNum>
        <w:abstractNum w:abstractNumId="4"><w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val="x"/></w:lvl></w:abstractNum>
        <w:num w:numId="7"><w:abstractNumId w:val="3"/></w:num>
        <w:num w:numId="8"><w:abstractNumId w:val="4"/></w:num></w:numbering>"#;
    let comments = r#"<w:comments><w:comment w:id="5" w:author="Ada"><w:p><w:r><w:t>Too long?</w:t></w:r></w:p></w:comment></w:comments>"#;
    let notes = r#"<w:footnotes><w:footnote w:type="separator" w:id="-1"><w:p/></w:footnote>
        <w:footnote w:id="2"><w:p><w:r><w:t>Without holidays.</w:t></w:r></w:p></w:footnote></w:footnotes>"#;
    let header = format!("<w:hdr>{}</w:hdr>", p("Confidential"));
    let numbered = |level: u8, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="7"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let styled = |style: &str, text: &str| {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let body = [
        styled("Baslik1", "Term"),
        numbered(1, "It begins today."),
        r#"<w:p><w:pPr><w:rPr><w:ins w:id="1"/></w:rPr><w:numPr><w:ilvl w:val="1"/><w:numId w:val="7"/></w:numPr>
           <w:pPrChange><w:pPr><w:numPr><w:numId w:val="8"/></w:numPr></w:pPr></w:pPrChange></w:pPr>
           <w:r><w:t xml:space="preserve">It ends after </w:t></w:r>
           <w:del w:author="Bob"><w:r><w:delText>12</w:delText></w:r></w:del><w:ins w:author="Bob"><w:r><w:t>24</w:t></w:r></w:ins>
           <w:r><w:t xml:space="preserve"> months</w:t></w:r><w:r><w:commentReference w:id="5"/></w:r><w:r><w:t>.</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p>"#.to_string(),
        numbered(2, "earlier, if both agree"),
        styled("Own", "Price &amp; payment"),
        numbered(1, "100 €"),
        r#"<w:p><w:pPr><w:numPr><w:numId w:val="8"/></w:numPr></w:pPr><w:r><w:t>a point</w:t></w:r></w:p>"#.to_string(),
        format!("<w:tbl><w:tr><w:tc>{}</w:tc><w:tc>{}{}</w:tc></w:tr><w:tr><w:tc><w:p/></w:tc><w:tc>{}</w:tc></w:tr></w:tbl>",
            p("Who"), p("Ada"), p("Bob"), p("both")),
    ]
    .concat();
    let piece = whole(word(
        &body,
        &[
            ("styles", "styles.xml", styles),
            ("numbering", "numbering.xml", numbers),
            ("comments", "comments.xml", comments),
            ("footnotes", "footnotes.xml", notes),
            ("header", "header1.xml", &header),
        ],
    ));
    assert_eq!(
        piece.text,
        "[Header of the pages: Confidential]\n\n\
         # 1. Term\n1.1 It begins today.\n\
         1.2 It ends after [deleted: 12][inserted: 24] months [comment by Ada: Too long?]. [note: Without holidays.]\n\
         (a) earlier, if both agree\n\n# 2. Price & payment\n2.1 100 €\n- a point\n\n\
         | Who | Ada / Bob |\n|  | both |"
    );
    assert!(piece.seen.changes);
    assert_eq!((piece.parts, piece.seen.hidden), (Parts::One, 0));
}

#[test]
fn what_nobody_sees_in_word_is_left_out() {
    let run = |how: &str, text: &str| {
        format!("<w:p><w:r><w:rPr>{how}</w:rPr><w:t>{text}</w:t></w:r></w:p>")
    };
    let body = [
        p("Seen"),
        run("<w:vanish/>", "VANISHED"),
        run(r#"<w:color w:val="FFFFFF"/>"#, "WHITE"),
        run(r#"<w:sz w:val="2"/>"#, "SPECK"),
        run(r#"<w:color w:val="FFFFFF"/><w:shd w:val="clear" w:fill="000080"/>"#, "White on blue"),
        run(r#"<w:vanish w:val="0"/>"#, "Not vanished"),
        format!(
            r#"<w:tbl><w:tr><w:tc><w:tcPr><w:shd w:fill="000000"/></w:tcPr>{}</w:tc><w:tc>{}{}</w:tc></w:tr></w:tbl>"#,
            run(r#"<w:color w:val="FFFFFF"/>"#, "White on black"),
            p("Black"),
            run(r#"<w:color w:val="FFFFFF"/>"#, "PALE")
        ),
        r#"<w:p><w:r><mc:AlternateContent xmlns:mc="m"><mc:Choice><w:drawing><w:txbxContent><w:p><w:r><w:t>In a box</w:t></w:r></w:p></w:txbxContent></w:drawing></mc:Choice>
           <mc:Fallback><w:txbxContent><w:p><w:r><w:t>In a box</w:t></w:r></w:p></w:txbxContent></mc:Fallback></mc:AlternateContent></w:r></w:p>"#.to_string(),
    ]
    .concat();
    let piece = whole(word(&body, &[]));
    let lines: Vec<&str> = piece.text.lines().filter(|l| !l.is_empty()).collect();
    assert_eq!(
        lines,
        [
            "Seen",
            "White on blue",
            "Not vanished",
            "| White on black | Black |",
            "In a box"
        ]
    );
    assert_eq!(piece.seen.hidden, "VANISHEDWHITESPECKPALE".len());
}

#[test]
fn slides_are_read_in_their_order_with_notes() {
    let root = RELATIONS.replace("WHERE", "ppt/presentation.xml");
    let slide = |more: &str, body: &str| {
        format!(r#"<p:sld {more}><p:cSld><p:spTree>{body}</p:spTree></p:cSld></p:sld>"#)
    };
    let shape = |kind: &str, text: &str| {
        format!(
            r#"<p:sp><p:nvPr><p:ph type="{kind}"/></p:nvPr><p:txBody><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
        )
    };
    let first = slide("", &[shape("ctrTitle", "Plan"), shape("body", "One"), shape("sldNum", "1"),
        "<p:graphicFrame><a:tbl><a:tr><a:tc><a:txBody><a:p><a:r><a:t>A</a:t></a:r></a:p></a:txBody></a:tc><a:tc><a:txBody><a:p><a:r><a:t>B</a:t></a:r></a:p></a:txBody></a:tc></a:tr></a:tbl></p:graphicFrame>".into()].concat());
    let second = slide(r#"show="0""#, &shape("title", "Old"));
    let notes = format!(
        "<p:notes>{}{}</p:notes>",
        shape("sldImg", "x"),
        shape("body", "Say hello")
    );
    let data = archive(&[
        ("_rels/.rels", &root),
        (
            "ppt/presentation.xml",
            r#"<p:presentation><p:sldIdLst><p:sldId id="257" r:id="b"/><p:sldId id="256" r:id="a"/></p:sldIdLst></p:presentation>"#,
        ),
        (
            "ppt/_rels/presentation.xml.rels",
            r#"<Relationships><Relationship Id="a" Type="t/slide" Target="slides/slide1.xml"/><Relationship Id="b" Type="t/slide" Target="slides/slide2.xml"/></Relationships>"#,
        ),
        ("ppt/slides/slide1.xml", &second),
        ("ppt/slides/slide2.xml", &first),
        (
            "ppt/slides/_rels/slide2.xml.rels",
            r#"<Relationships><Relationship Id="n" Type="t/notesSlide" Target="../notesSlides/n1.xml"/></Relationships>"#,
        ),
        ("ppt/notesSlides/n1.xml", &notes),
    ]);
    let piece = whole(data);
    assert_eq!(
        piece.text,
        "[Slide 1]\n# Plan\nOne\n| A | B |\n[Notes: Say hello]\n\n[Slide 2 (hidden)]\n# Old"
    );
    assert_eq!((piece.parts, piece.count), (Parts::Slides, 2));
}

fn sheets() -> Vec<u8> {
    let root = RELATIONS.replace("WHERE", "xl/workbook.xml");
    let long: String = (3..2000)
        .map(|n| {
            format!(r#"<row r="{n}"><c r="A{n}"><v>{n}</v></c><c r="C{n}"><v>0.5</v></c></row>"#)
        })
        .collect();
    let first = format!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>
        <row r="1"><c r="A1" t="inlineStr"><is><t>Day</t></is></c><c r="B1" t="inlineStr"><is><t>Sum</t></is></c></row>
        <row r="2"><c r="A2" s="1"><v>46383</v></c><c r="B2"><f>B1*2</f><v>0.30000000000000004</v></c></row>{long}</sheetData></worksheet>"#
    );
    archive(&[
        ("[Content_Types].xml", "<Types/>"),
        ("_rels/.rels", &root),
        (
            "xl/workbook.xml",
            r#"<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Sales" sheetId="1" r:id="a"/><sheet name="Secret" sheetId="2" state="hidden" r:id="b"/></sheets></workbook>"#,
        ),
        (
            "xl/_rels/workbook.xml.rels",
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="a" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="b" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="s" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#,
        ),
        (
            "xl/styles.xml",
            r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><cellXfs count="2"><xf numFmtId="0"/><xf numFmtId="14"/></cellXfs></styleSheet>"#,
        ),
        ("xl/worksheets/sheet1.xml", &first),
        (
            "xl/worksheets/sheet2.xml",
            r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="4"><c r="B4" t="b"><v>1</v></c></row></sheetData></worksheet>"#,
        ),
    ])
}

#[test]
fn sheets_are_read_by_rows_with_days_as_days() {
    let piece = whole(sheets());
    assert!(
        piece.text.starts_with(
            "[Sheet 1 “Sales”, A1:C1999]\n1\tDay\tSum\n2\t2026-12-27\t0.3\n3\t3\t\t0.5\n"
        ),
        "{}",
        &piece.text[..200]
    );
    assert!(
        piece
            .text
            .ends_with("\n1999\t1999\t\t0.5\n\n[Sheet 2 “Secret” (hidden), B4:B4]\n4\tTRUE")
    );
    assert_eq!((piece.parts, piece.count), (Parts::Sheets, 2));
}

#[test]
fn open_documents_are_read() {
    let content = r##"<office:document-content><office:automatic-styles>
        <style:style style:name="T1"><style:text-properties fo:color="#ffffff"/></style:style></office:automatic-styles>
        <office:body><office:text><text:tracked-changes><text:p>GONE</text:p></text:tracked-changes>
        <text:h text:outline-level="2">Offer</text:h><text:p>Two<text:s text:c="2"/>rooms<text:tab/>and
        a bath<office:annotation><dc:creator>Ada</dc:creator><dc:date>2026</dc:date><text:p>Which floor?</text:p></office:annotation>.<text:span text:style-name="T1">WHITE</text:span></text:p>
        <text:list><text:list-item><text:p>first</text:p><text:list><text:list-item><text:p>inner</text:p></text:list-item></text:list></text:list-item></text:list>
        <table:table><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p><text:p>c</text:p></table:table-cell></table:table-row></table:table>
        </office:text></office:body></office:document-content>"##;
    let kind = |k: &str| format!("application/vnd.oasis.opendocument.{k}");
    let piece = whole(archive(&[
        ("mimetype", &kind("text")),
        ("content.xml", content),
    ]));
    let lines: Vec<&str> = piece
        .text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    assert_eq!(
        lines,
        [
            "## Offer",
            "Two  rooms\tand         a bath [comment: Which floor?].",
            "- first",
            "  - inner",
            "| a | b / c |"
        ]
    );
    assert_eq!(piece.seen.hidden, 5);

    let slides = r#"<office:document-content><office:body><office:presentation>
        <draw:page><draw:frame><draw:text-box><text:p>Hello</text:p></draw:text-box></draw:frame>
        <presentation:notes><draw:frame><text:p>Wave</text:p></draw:frame></presentation:notes></draw:page>
        <draw:page><text:p>Bye</text:p></draw:page></office:presentation></office:body></office:document-content>"#;
    let read = text(archive(&[
        ("mimetype", &kind("presentation")),
        ("content.xml", slides),
    ]));
    assert_eq!(read, "[Slide 1]\nHello\n[Notes: Wave]\n\n[Slide 2]\nBye");
}

#[test]
fn a_long_document_is_read_in_pieces_that_make_the_whole() {
    let paragraphs: String = (0..900).map(|n| p(&format!("Paragraph {n} çğı"))).collect();
    let pages: Vec<String> = (0..30)
        .map(|n| at(72, 700, &format!("On page {n}")))
        .collect();
    let pages: Vec<(&str, &str)> = pages.iter().map(|p| (p.as_str(), "")).collect();
    for (data, room) in [
        (word(&paragraphs, &[]), 1000),
        (sheets(), 700),
        (pdf(&pages), 120),
        (pdf(&pages), 7),
    ] {
        let all = text(data.clone());
        let heading = |l: &&str| !l.starts_with('[') && !l.is_empty();
        let mut lines = Vec::new();
        let mut from = Place::default();
        for _ in 0..500 {
            let piece = read(data.clone(), from, room).unwrap();
            assert!(piece.text.chars().count() < room + 60);
            lines.push(piece.text);
            match piece.next {
                Some(next) => {
                    assert!(next.part > from.part || next.at > from.at);
                    from = next;
                }
                None => break,
            }
        }
        assert!(lines.len() > 4);
        let joined: String = lines
            .iter()
            .flat_map(|t| {
                t.lines()
                    .filter(heading)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect();
        let want: String = all.lines().filter(heading).collect();
        assert_eq!(joined, want);
    }
    // From the page somebody asks for.
    let from = Place { part: 28, at: 0 };
    let piece = read(pdf(&pages), from, 1000).unwrap();
    assert_eq!(piece.text, "[Page 29]\nOn page 28\n\n[Page 30]\nOn page 29");
    let beyond = Place { part: 30, at: 0 };
    assert_eq!(read(pdf(&pages), beyond, 10), Err(Unreadable::NoPart(30)));
}

#[test]
fn what_is_no_document_is_told_apart() {
    let of = |data: Vec<u8>| read(data, Place::default(), 100);
    let container = |name: &str| {
        let mut data = vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
        data.extend([0; 600]);
        data.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        data
    };
    assert_eq!(of(b"GIF89a".to_vec()), Err(Unreadable::Other));
    assert_eq!(of(Vec::new()), Err(Unreadable::Other));
    assert_eq!(of(container("EncryptedPackage")), Err(Unreadable::Locked));
    assert_eq!(of(container("WordDocument")), Err(Unreadable::Other));
    assert_eq!(of(archive(&[("a.txt", "hello")])), Err(Unreadable::Other));
    assert_eq!(
        of(b"PK\x03\x04 and no more".to_vec()),
        Err(Unreadable::Broken)
    );
    assert_eq!(
        of(b"%PDF-1.7 and no more".to_vec()),
        Err(Unreadable::Broken)
    );
    let locked = r#"<manifest:manifest><manifest:file-entry><manifest:encryption-data/></manifest:file-entry></manifest:manifest>"#;
    let open = archive(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("META-INF/manifest.xml", locked),
        ("content.xml", "\u{1}\u{2}"),
    ]);
    assert_eq!(of(open), Err(Unreadable::Locked));
}
