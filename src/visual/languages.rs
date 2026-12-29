// Native samples are shared by the history, copy and glyph coverage checks.
pub(crate) const SAMPLES: &[(&str, &str)] = &[
    (
        "ko",
        "안녕하세요. 한글을 읽고 쓸 수 있어요. 값 꽃 힣 ㅋㅋ ㅏ",
    ),
    ("zh-Hans", "简体中文，输入与复制。"),
    ("zh-Hant", "繁體中文，輸入與複製。臺灣香港"),
    ("ja", "こんにちは、世界。ひらがなとカタカナ、漢字を読む。"),
    ("en", "Hello, world! It’s 10°C."),
    ("es", "¡Hola, mundo! ¿Cómo estás? España"),
    ("fr", "Bonjour, où êtes-vous ? Ça va très bien, cœur."),
    ("de", "Grüße aus Köln und München! Straße"),
    ("pt", "Olá, mundo! São Paulo, português, amanhã."),
    ("it", "Ciao, perché è così? Città"),
    ("nl", "Goedemorgen, België en Nederland!"),
    ("sv", "Hej världen! Åäö"),
    ("da", "Hej verden! Rødgrød med fløde"),
    ("nb", "Hei verden! Blåbær og snø"),
    ("fi", "Hyvää päivää! Yö"),
    ("is", "Góðan daginn, Ísland! Þjóð"),
    ("pl", "Zażółć gęślą jaźń."),
    ("cs", "Příliš žluťoučký kůň úpěl ďábelské ódy."),
    ("sk", "Dobrý deň, ľúbim slovenčinu."),
    ("hu", "Árvíztűrő tükörfúrógép"),
    ("ro", "Bună ziua, România! Știință"),
    ("hr", "Dobar dan! Čćđšž"),
    ("sl", "Živjo, svet! Čšž"),
    ("et", "Tere päevast! Õun"),
    ("lv", "Sveika, pasaule! Āčēģīķļņšūž"),
    ("lt", "Labas, pasauli! Ąčęėįšųūž"),
    ("tr", "İyi günler! İstanbul, ışık, çığ"),
    ("az", "Salam, dünya! Azərbaycan dili"),
    ("el", "Καλημέρα κόσμε! Ελληνικά"),
    ("ru", "Привет, мир! Ёж"),
    ("uk", "Привіт, світе! Україна, Ґанок, Є"),
    ("be", "Добры дзень! Беларусь, ў"),
    ("bg", "Здравей, свят! България"),
    ("sr", "Здраво, свете! Љубав и срећа"),
    ("kk", "Сәлем, әлем! Қазақ тілі, ұңіүғқөһ"),
    ("uz", "Salom, dunyo! Oʻzbek tili"),
    ("mn", "Сайн байна уу? Монгол хэл, өү"),
    ("hy", "Բարև աշխարհ։ Հայերեն"),
    ("ka", "გამარჯობა, მსოფლიო! ქართული"),
    ("ar", "مرحبًا بالعالم، اللغة العربية"),
    ("fa", "سلام دنیا، زبان فارسی، گچ پژ"),
    ("ur", "ہیلو دنیا، اردو زبان، ٹھے ڑ"),
    ("ps", "سلام نړۍ، پښتو ژبه"),
    ("he", "שלום עולם! עברית"),
    ("hi", "नमस्ते दुनिया। हिन्दी भाषा"),
    ("mr", "नमस्कार जग! मराठी भाषा"),
    ("ne", "नमस्कार संसार। नेपाली भाषा"),
    ("bn", "হ্যালো বিশ্ব! বাংলা ভাষা"),
    ("pa", "ਸਤ ਸ੍ਰੀ ਅਕਾਲ ਦੁਨੀਆ! ਪੰਜਾਬੀ"),
    ("gu", "નમસ્તે દુનિયા! ગુજરાતી"),
    ("or", "ନମସ୍କାର ବିଶ୍ୱ! ଓଡ଼ିଆ"),
    ("ta", "வணக்கம் உலகம்! தமிழ்"),
    ("te", "నమస్కారం ప్రపంచం! తెలుగు"),
    ("kn", "ನಮಸ್ಕಾರ ಜಗತ್ತು! ಕನ್ನಡ"),
    ("ml", "നമസ്കാരം ലോകമേ! മലയാളം"),
    ("si", "ආයුබෝවන් ලෝකය! සිංහල"),
    ("th", "สวัสดีชาวโลก ภาษาไทย"),
    ("vi", "Xin chào thế giới! Tiếng Việt, đường phố"),
    ("id", "Halo dunia! Bahasa Indonesia"),
    ("ms", "Selamat datang ke Malaysia!"),
    ("fil", "Kumusta, mundo! Wikang Filipino"),
    ("my", "မင်္ဂလာပါ ကမ္ဘာ မြန်မာစာ"),
    ("km", "សួស្តីពិភពលោក ភាសាខ្មែរ"),
    ("lo", "ສະບາຍດີໂລກ ພາສາລາວ"),
    ("bo", "བཀྲ་ཤིས་བདེ་ལེགས། བོད་ཡིག"),
    ("am", "ሰላም ዓለም። አማርኛ"),
    ("sw", "Habari za dunia! Kiswahili"),
    ("ha", "Sannu duniya! Ƙasa, ɗan, ɓoye"),
    ("yo", "Ẹ káàárọ̀! Èdè Yorùbá"),
    ("ig", "Ndewo ụwa! Asụsụ Igbo"),
    ("zu", "Sawubona mhlaba! isiZulu"),
    ("af", "Goeiedag wêreld! Afrikaans"),
];

#[cfg(target_os = "macos")]
#[test]
fn multilingual_desktop_faces() {
    use super::*;
    let ctx = Context::default();
    install(&ctx);
    let _ = ctx.run(Default::default(), |ctx| {
        ctx.fonts_mut(|fonts| {
            let mut failures = Vec::new();
            for family in [
                FontFamily::Proportional,
                FontFamily::Name("Strong".into()),
                FontFamily::Monospace,
            ] {
                let font = FontId::new(16., family.clone());
                let mut missing = Vec::new();
                for &(lang, sample) in SAMPLES {
                    if let Some(ch) = sample.chars().find(|&ch| !fonts.has_glyph(&font, ch)) {
                        missing.push(format!("{lang}:{ch}"));
                        continue;
                    }
                    let galley = fonts.layout_no_wrap(sample.into(), font.clone(), Color32::WHITE);
                    assert_eq!(galley.text(), sample);
                    for glyph in galley.rows.iter().flat_map(|row| &row.glyphs) {
                        if !glyph.chr.is_whitespace() && glyph.uv_rect.is_nothing() {
                            missing.push(format!("{lang}: blank {:?}", glyph.chr));
                            break;
                        }
                    }
                    assert!(galley.size().is_finite() && galley.size().x > 0.);
                }
                let absent = ('가'..='힣')
                    .filter(|&ch| !fonts.has_glyph(&font, ch))
                    .count();
                println!(
                    "{family:?}: {}/{} samples, {}/11172 Hangul syllables",
                    SAMPLES.len() - missing.len(),
                    SAMPLES.len(),
                    11172 - absent
                );
                if absent != 0 || !missing.is_empty() {
                    failures.push(format!(
                        "{family:?}: {absent} missing syllables, {missing:?}"
                    ));
                }
            }
            assert!(failures.is_empty(), "{}", failures.join("\n"));
        });
    });
}

#[cfg(target_os = "macos")]
#[test]
fn multilingual_hangul_rasterization() {
    use super::*;
    let ctx = Context::default();
    install(&ctx);
    // Keep each frame small enough to let the glyph atlas evict old pages.
    let syllables = ('가'..='힣').collect::<Vec<_>>();
    for family in [
        FontFamily::Proportional,
        FontFamily::Name("Strong".into()),
        FontFamily::Monospace,
    ] {
        let font = FontId::new(16., family);
        for chunk in syllables.chunks(256) {
            let _ = ctx.run(Default::default(), |ctx| {
                let galley = ctx.fonts_mut(|f| {
                    f.layout_no_wrap(chunk.iter().collect(), font.clone(), Color32::WHITE)
                });
                assert_eq!(galley.rows[0].glyphs.len(), chunk.len());
                for g in &galley.rows[0].glyphs {
                    assert!(
                        !g.uv_rect.is_nothing() && g.advance_width > 0.,
                        "{font:?}: {}",
                        g.chr
                    );
                }
            });
        }
    }
}
