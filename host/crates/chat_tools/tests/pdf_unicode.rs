use earendel_chat_tools::{pdf, write::prepare};
use earendel_documents::{extract_in_thread, Kind, LIMITS};

fn pages(content: &str) -> Vec<String> {
    let bytes = prepare("review.pdf", content, None).unwrap().1;
    assert!(pdf::readable(&bytes, content));
    assert!(!pdf::readable(&bytes[..bytes.len() / 2], content));
    let doc = extract_in_thread(Kind::Pdf, &bytes, &LIMITS).unwrap();
    doc.pages.into_iter().map(|p| p.text).collect()
}

#[cfg(target_os = "macos")]
#[test]
fn the_download_preserves_multilingual_names_and_exact_amounts() {
    let content="# 四半期の報告\n\n| 支店 | 金額 | Комментарий |\n|---|---:|---|\n| 東京 | −12,35 € | Проверка |\n| 서울 | 1.234.567,89 € | Ελληνικά |\n\n[pagebreak]\n\n## 年度报告\n\n漢字とひらがな、カタカナ。\n\nPříliš žluťoučký kůň\n";
    let text = pages(content);
    assert_eq!(text.len(), 2, "{text:?}");
    for part in [
        "四半期の報告",
        "支店",
        "金額",
        "東京",
        "서울",
        "12,35",
        "1.234.567,89",
        "Проверка",
        "Ελληνικά",
    ] {
        assert!(text[0].contains(part), "missing {part}: {text:?}");
    }
    for part in ["年度报告", "漢字とひらがな", "カタカナ", "Příliš"] {
        assert!(text[1].contains(part), "{text:?}")
    }
    assert!(
        text[0].contains("−12,35") || text[0].contains("-12,35"),
        "{text:?}"
    );
    assert!(text.iter().all(|p| !p.contains(['?', '\u{fffd}'])));
}

#[cfg(target_os = "macos")]
#[test]
fn headers_follow_multilingual_table_rows_across_pages() {
    let mut content = String::from("| 地域 | 支出 | 注記 |\n|---|---:|---|\n");
    for i in 0..50 {
        content.push_str(&format!(
            "| 第{i:02}支店 | −150,00 € | {} |\n",
            "見積金額の明細と前年実績との差額を確認。".repeat(4)
        ));
    }
    let text = pages(&content);
    assert!(text.len() >= 2);
    for page in &text {
        assert_eq!(page.matches("地域").count(), 1, "{page}");
        assert!(page.contains("150,00"), "{page}");
    }
    let text = text.join("");
    for i in 0..50 {
        assert_eq!(text.matches(&format!("第{i:02}支店")).count(), 1);
    }
}

#[test]
fn unavailable_glyphs_remain_identifiable_beside_numbers() {
    let text = pages("Unknown scalar \u{10ffff} at 123.45.");
    assert!(text[0].contains("[U+10FFFF]"), "{text:?}");
    assert!(text[0].contains("123.45"), "{text:?}");
}
