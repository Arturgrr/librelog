use super::*;

fn format(text: &str, style: DictationStyle, languages: &[&str]) -> String {
    apply_style(
        text,
        &StyleRules {
            style,
            languages: languages.iter().map(|tag| (*tag).to_owned()).collect(),
            paragraphs: false,
        },
    )
}

/// One dictation in Polished, Casual and Notes.
fn styled(text: &str, languages: &[&str]) -> [String; 3] {
    [
        DictationStyle::Polished,
        DictationStyle::Casual,
        DictationStyle::Notes,
    ]
    .map(|style| format(text, style, languages))
}

/// Dictations as speech models write them, in English and Portuguese, which Literal, the
/// default, must keep byte for byte.
const CORPUS: &[(&str, &str)] = &[
    ("en", "Sounds good, see you at 5."),
    ("en", "Um, buy milk. Call the dentist. Book the flights."),
    ("en", "i'm running late  start without me"),
    ("en", "Send it to john@gmail.com"),
    ("en", "I'm gonna call Ravi tomorrow, he said \"gonna win\"."),
    ("en", " Shopping list: eggs, milk, and bread. \n"),
    ("pt-BR", "Éé, vou pra casa agora, tá?"),
    ("pt-BR", "Oi, tudo bem? Te mando o arquivo amanhã."),
    ("pt-BR", "Lista de compras: ovos, leite e pão."),
    (
        "pt-BR",
        "Então, primeiro, comprar pão. E depois ligar pro João.",
    ),
    ("pt-BR", "Tá, entendi. A gente se fala."),
    ("pt-BR", "O e-mail é joao@acme.com.br, manda lá"),
];

#[test]
fn literal_keeps_every_dictation_exactly() {
    for (language, text) in CORPUS {
        assert_eq!(
            format(text, DictationStyle::Literal, &[language]),
            *text,
            "{text}"
        );
        assert_eq!(format(text, DictationStyle::Literal, &[]), *text, "{text}");
    }
}

#[test]
fn empty_dictations_stay_empty() {
    for style in [
        DictationStyle::Polished,
        DictationStyle::Casual,
        DictationStyle::Notes,
    ] {
        assert_eq!(format("  \n\t ", style, &["en"]), "");
        assert_eq!(format("um", style, &["en"]), "");
    }
}

#[test]
fn english_dictations_read_differently_in_each_style() {
    assert_eq!(
        styled("Sounds good, see you at 5.", &["en"]),
        [
            "Sounds good, see you at 5.",
            "sounds good, see you at 5",
            "Sounds good, see you at 5",
        ]
    );
    assert_eq!(
        styled("Um, buy milk. Call the dentist. Book the flights.", &["en"]),
        [
            "Buy milk. Call the dentist. Book the flights.",
            "buy milk. call the dentist. book the flights",
            "- Buy milk\n- Call the dentist\n- Book the flights",
        ]
    );
    assert_eq!(
        styled("i'm running late  start without me", &["en-US"]),
        [
            "I'm running late start without me.",
            "i'm running late start without me",
            "I'm running late start without me",
        ]
    );
    assert_eq!(
        styled("Yeah, I'll text John about the iPhone order.", &["en"]),
        [
            "Yeah, I'll text John about the iPhone order.",
            "yeah i'll text John about the iPhone order",
            "I'll text John about the iPhone order",
        ]
    );
}

#[test]
fn portuguese_dictations_read_differently_in_each_style() {
    assert_eq!(
        styled("Éé, vou pra casa agora, tá?", &["pt-BR"]),
        [
            "Vou para casa agora, tá?",
            "vou pra casa agora, tá?",
            "Vou pra casa agora, tá?",
        ]
    );
    assert_eq!(
        styled("Oi, tudo bem? Te mando o arquivo amanhã.", &["pt-BR"]),
        [
            "Oi, tudo bem? Te mando o arquivo amanhã.",
            "oi tudo bem? te mando o arquivo amanhã",
            "- Oi, tudo bem?\n- Te mando o arquivo amanhã",
        ]
    );
    assert_eq!(
        styled(
            "Então, primeiro, comprar pão. E depois ligar pro João.",
            &["pt-BR"]
        ),
        [
            "Então, primeiro, comprar pão. E depois ligar para o João.",
            "então primeiro, comprar pão. e depois ligar pro João",
            "- Comprar pão\n- Ligar pro João",
        ]
    );
    assert_eq!(
        styled("Lista de compras: ovos, leite e pão.", &["pt"]),
        [
            "Lista de compras: ovos, leite e pão.",
            "lista de compras: ovos, leite e pão",
            "Lista de compras:\n- Ovos\n- Leite\n- Pão",
        ]
    );
}

/// "tá" and "pro" are also an answer and a word, and a quote or a name keeps what was said.
#[test]
fn polished_writes_out_only_unambiguous_informal_forms() {
    let polished = |text| format(text, DictationStyle::Polished, &["pt-BR"]);
    assert_eq!(
        polished("tá bom, cê vem? tô saindo"),
        "Está bom, você vem? Estou saindo."
    );
    assert_eq!(polished("Tá, entendi"), "Tá, entendi.");
    assert_eq!(polished("comprei a versão pro"), "Comprei a versão pro.");
    assert_eq!(
        polished("ele disse \"tô fora\" e saiu"),
        "Ele disse \"tô fora\" e saiu."
    );
    let english = |text| format(text, DictationStyle::Polished, &["en"]);
    assert_eq!(
        english("i'm gonna call Ravi, he said \"gonna win\""),
        "I'm going to call Ravi, he said \"gonna win\""
    );
    assert_eq!(english("play Gonna Fly Now"), "Play Gonna Fly Now.");
}

/// "um" is Portuguese for "a" and "i" is Italian for "the": with several languages, or one
/// without rules, only the rules for every language run. So with "auto": the model may have heard
/// a language other than the ones listed with it.
#[test]
fn unknown_or_mixed_languages_get_only_the_rules_for_every_language() {
    assert_eq!(
        format("um café, por favor", DictationStyle::Casual, &["pt-BR"]),
        "um café, por favor"
    );
    assert_eq!(
        format("um let's go", DictationStyle::Polished, &["en"]),
        "Let's go."
    );
    for languages in [
        &[][..],
        &["auto"],
        &["auto", "en"],
        &["it-IT"],
        &["en", "pt-BR"],
    ] {
        assert_eq!(
            format(
                "i think it's gonna work",
                DictationStyle::Polished,
                languages
            ),
            "I think it's gonna work.",
            "{languages:?}"
        );
        assert_eq!(
            format("vou pra casa", DictationStyle::Polished, languages),
            "Vou pra casa.",
            "{languages:?}"
        );
        assert_eq!(
            format("Yeah, sure.", DictationStyle::Casual, languages),
            "yeah, sure",
            "{languages:?}"
        );
    }
    // Hesitations follow "Remove hesitations", which knows both languages at once.
    assert_eq!(
        format(
            "Um, eu quero um café",
            DictationStyle::Polished,
            &["en", "pt"]
        ),
        "Um, eu quero um café."
    );
}

#[test]
fn styles_keep_addresses_names_and_acronyms() {
    assert_eq!(
        format("john@gmail.com", DictationStyle::Polished, &["en"]),
        "john@gmail.com"
    );
    assert_eq!(
        format(
            "john@gmail.com is mine. call me",
            DictationStyle::Polished,
            &["en"]
        ),
        "john@gmail.com is mine. Call me."
    );
    assert_eq!(
        format(
            "O e-mail é joao@acme.com.br, manda lá",
            DictationStyle::Casual,
            &["pt-BR"]
        ),
        "o e-mail é joao@acme.com.br, manda lá"
    );
    assert_eq!(
        format("NASA launched it. Wow!", DictationStyle::Casual, &["en"]),
        "NASA launched it. wow!"
    );
    assert_eq!(
        format(
            "Dr. Patel called. Call her back.",
            DictationStyle::Notes,
            &["en"]
        ),
        "- Dr. Patel called\n- Call her back"
    );
    assert_eq!(
        format(
            "A Dra. Ana ligou. Retornar amanhã.",
            DictationStyle::Notes,
            &["pt-BR"]
        ),
        "- A Dra. Ana ligou\n- Retornar amanhã"
    );
}

#[test]
fn casual_keeps_the_stop_of_a_long_message_and_polished_ends_each_line() {
    assert_eq!(
        format("One. Two. Three. Four.", DictationStyle::Casual, &["en"]),
        "one. two. three. four."
    );
    assert_eq!(
        format("Hi.\nSee you.", DictationStyle::Casual, &["en"]),
        "hi.\nsee you."
    );
    assert_eq!(
        format("Vamos ver...", DictationStyle::Casual, &["pt"]),
        "vamos ver..."
    );
    assert_eq!(
        format("first line\nsecond line", DictationStyle::Polished, &["en"]),
        "First line.\nSecond line."
    );
    assert_eq!(
        format("Oi Ana,", DictationStyle::Polished, &["pt"]),
        "Oi Ana,"
    );
    assert_eq!(
        format("好的，明天见", DictationStyle::Polished, &[]),
        "好的，明天见。"
    );
}

/// Notes reads the lines "Spoken formatting" already wrote and keeps a connective that means
/// something ("Segundo o João").
#[test]
fn notes_keeps_spoken_lines_and_meaningful_openings() {
    assert_eq!(
        format(
            "Pauta\n- e aí revisar o contrato.\n- Segundo o João, assinar sexta.",
            DictationStyle::Notes,
            &["pt-BR"]
        ),
        "Pauta\n- Revisar o contrato\n- Segundo o João, assinar sexta"
    );
    assert_eq!(
        format(
            "Shopping list: eggs, milk or bread.",
            DictationStyle::Notes,
            &["en"]
        ),
        "Shopping list:\n- Eggs\n- Milk\n- Bread"
    );
    assert_eq!(
        format("Note: the build is green.", DictationStyle::Notes, &["en"]),
        "Note: the build is green"
    );
    // Without a language, a colon list splits at commas only.
    assert_eq!(
        format("Lista: ovos, leite, pão", DictationStyle::Notes, &[]),
        "Lista:\n- Ovos\n- Leite\n- Pão"
    );
}
