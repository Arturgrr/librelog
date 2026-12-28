use super::*;

const ALL: [Kind; 5] = [
    Kind::Cards,
    Kind::Documents,
    Kind::Emails,
    Kind::Phones,
    Kind::Secrets,
];

fn redact(text: &str) -> String {
    Redactor::new(ALL).redact(text)
}

/// Every case is a text and what is sent instead.
fn check(cases: &[(&str, &str)]) {
    let failed: Vec<String> = cases
        .iter()
        .filter_map(|(text, wanted)| {
            let got = redact(text);
            (got != *wanted).then(|| format!("{text}\n  got    {got}\n  wanted {wanted}"))
        })
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn hides_cards_and_accounts_written_and_spoken() {
    check(&[
        (
            "Card 4111 1111 1111 1111, exp 12/29",
            "Card [CARD 1], exp 12/29",
        ),
        ("4111-1111-1111-1111", "[CARD 1]"),
        ("amex 378282246310005 ok", "amex [CARD 1] ok"),
        ("O cartão é 5555 5555 5555 4444.", "O cartão é [CARD 1]."),
        (
            "o número do cartão é quatro um um um, um um um um, um um um um, um um um um, tá?",
            "o número do cartão é [CARD 1], tá?",
        ),
        ("it's 4 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1", "it's [CARD 1]"),
        ("4111, 1111, 1111, 1111", "[CARD 1]"),
        (
            "forty-one eleven, eleven eleven, eleven eleven, eleven eleven",
            "[CARD 1]",
        ),
        // A digit misheard: the word "cartão" is enough.
        ("meu cartão 4111 1111 1111 1112", "meu cartão [CARD 1]"),
        (
            "cvv 123 e validade 12/29",
            "cvv [CARD CODE 1] e validade 12/29",
        ),
        (
            "código de segurança é um dois três",
            "código de segurança é [CARD CODE 1]",
        ),
        ("IBAN: GB82 WEST 1234 5698 7654 32.", "IBAN: [IBAN 1]."),
        ("BR1800360305000010009795493C1", "[IBAN 1]"),
    ]);
}

#[test]
fn hides_documents_written_and_spoken() {
    check(&[
        ("CPF 529.982.247-25", "CPF [CPF 1]"),
        ("52998224725", "[CPF 1]"),
        (
            "meu cpf é cinco dois nove, nove oito dois, dois quatro sete, dois cinco",
            "meu cpf é [CPF 1]",
        ),
        (
            "cinco dois nove ponto nove oito dois ponto dois quatro sete traço vinte e cinco",
            "[CPF 1]",
        ),
        (
            "quinhentos e vinte e nove novecentos e oitenta e dois duzentos e quarenta e sete vinte e cinco",
            "[CPF 1]",
        ),
        ("o cpf dela é 529.982.247-26", "o cpf dela é [CPF 1]"),
        ("CNPJ 11.222.333/0001-81", "CNPJ [CNPJ 1]"),
        ("12.ABC.345/01DE-35 é novo", "[CNPJ 1] é novo"),
        ("RG 12.345.678-X", "RG [RG 1]"),
        (
            "identidade um dois três quatro cinco seis sete oito",
            "identidade [RG 1]",
        ),
        ("passaporte FZ123456", "passaporte [PASSPORT 1]"),
        (
            "my passport number is 123456789",
            "my passport number is [PASSPORT 1]",
        ),
        ("SSN 219-09-9999", "SSN [SSN 1]"),
        (
            "my social security number is two one nine oh nine nine nine nine nine",
            "my social security number is [SSN 1]",
        ),
        ("minha CNH é 04512345678", "minha CNH é [ID 1]"),
    ]);
}

#[test]
fn hides_emails_and_phones_written_and_spoken() {
    check(&[
        (
            "write to ana.silva+x@acme.com.br, ok",
            "write to [EMAIL 1], ok",
        ),
        ("joao ponto silva arroba gmail ponto com", "[EMAIL 1]"),
        ("é maria arroba empresa.com.br viu", "é [EMAIL 1] viu"),
        ("my email is john at acme dot com", "my email is [EMAIL 1]"),
        ("john dot smith at acme dot co dot uk", "[EMAIL 1]"),
        ("ligue (11) 98765-4321", "ligue [PHONE 1]"),
        ("+55 11 98765-4321", "[PHONE 1]"),
        ("11987654321", "[PHONE 1]"),
        ("+1 415 555 2671", "[PHONE 1]"),
        ("415-555-2671", "[PHONE 1]"),
        (
            "meu telefone é onze nove oito sete meia cinco quatro três dois um",
            "meu telefone é [PHONE 1]",
        ),
        (
            "meu whats é onze, nove oito sete seis cinco, quatro três dois um",
            "meu whats é [PHONE 1]",
        ),
        ("call me at 555 0123 99", "call me at [PHONE 1]"),
    ]);
}

#[test]
fn hides_passwords_keys_and_tokens() {
    check(&[
        ("my password is hunter2.", "my password is [SECRET 1]."),
        (
            "a senha do wifi é Girassol#42, anota",
            "a senha do wifi é [SECRET 1], anota",
        ),
        (
            "minha senha é girassol quarenta e dois",
            "minha senha é [SECRET 1]",
        ),
        (
            "the password is battery horse staple",
            "the password is [SECRET 1]",
        ),
        ("password: s3cr3t!x", "password: [SECRET 1]"),
        ("API_KEY=abc123def", "API_KEY=[SECRET 1]"),
        ("{\"token\": \"abc-123\"}", "{\"token\": [SECRET 1]}"),
        ("o pin é quatro três dois um", "o pin é [SECRET 1]"),
        ("use AKIAIOSFODNN7EXAMPLE now", "use [SECRET 1] now"),
        ("postgres://app:p4ss@db/x", "postgres://app:[SECRET 1]@db/x"),
        (
            "Authorization: Bearer abcdefghijklmnop1234",
            "Authorization: Bearer [SECRET 1]",
        ),
    ]);
}

#[test]
fn leaves_other_numbers_and_words() {
    let texts = [
        "On 2026-12-23 at 14:30 we had 12 people, 3 teams and R$ 12.345.678,90.",
        "Order 550e8400-e29b-41d4-a716-446655440000 shipped",
        "The secret is consistency; each token is about four letters",
        "The password is wrong and the token is expired.",
        "A senha é a mesma, não muda.",
        "Look at github.com and meet at acme dot com",
        "Entre 1990 e 2024, uma ou duas vezes, vinte e três pessoas.",
        "The numbers were 10, 20, 30, 40, 50 and 60",
        "timestamp 1766500000000",
        "version 0.22.0-beta.1, port 8080, IP 192.168.100.200",
        "one two three testing",
        "O faturamento foi de 1.234.567.890,12",
    ];
    for text in texts {
        assert_eq!(redact(text), text);
    }
}

#[test]
fn finds_only_the_chosen_kinds() {
    let text = "ana@acme.com paid with 4111111111111111";
    assert_eq!(
        Redactor::new([Kind::Cards]).redact(text),
        "ana@acme.com paid with [CARD 1]"
    );
    assert_eq!(Redactor::new([]).redact(text), text);
}

#[test]
fn a_value_keeps_its_label_and_comes_back_from_the_answer() {
    let mut redactor = Redactor::new(ALL);
    assert_eq!(redactor.redact("a@b.com, c@d.com"), "[EMAIL 1], [EMAIL 2]");
    assert_eq!(
        redactor.redact("C@D.com and x@y.com"),
        "[EMAIL 2] and [EMAIL 3]"
    );
    assert_eq!(
        redactor.restore(r"\[EMAIL 1\], [email 2], [EMAIL 9], [Note 1]"),
        "a@b.com, c@d.com, [EMAIL 9], [Note 1]"
    );
    // Spoken and written mentions are one value, given back in digits.
    let mut spoken = Redactor::new(ALL);
    let text = spoken
        .redact("cpf cinco dois nove nove oito dois dois quatro sete dois cinco, 529.982.247-25");
    assert_eq!(text, "cpf [CPF 1], [CPF 1]");
    assert_eq!(spoken.restore(&text), "cpf 529.982.247-25, 529.982.247-25");
}

#[test]
fn a_label_already_in_the_text_is_never_given_to_a_value() {
    let (texts, replacements) = redact_all(
        &["a@b.com".to_string(), "keep [EMAIL 1] as it is".to_string()],
        &ALL,
    );
    assert_eq!(texts, ["[EMAIL 2]", "keep [EMAIL 1] as it is"]);
    assert_eq!(replacements[0].label, "[EMAIL 2]");
}

#[test]
fn json_stays_valid_both_ways() {
    let mut redactor = Redactor::new(ALL);
    let mut value = serde_json::json!({
        "text": "my password is \"a\\\"b\"",
        "nested": "{\"note\":\"mail a@b.com\"}",
        "count": 3,
    });
    let before = value.clone();
    redactor.redact_json(&mut value);
    assert_eq!(value["nested"], "{\"note\":\"mail [EMAIL 1]\"}");
    assert!(!value.to_string().contains("a@b.com"));
    redactor.restore_json(&mut value);
    assert_eq!(value, before);
}

#[test]
fn a_number_said_over_several_words_is_hidden_in_the_words_too() {
    let mut redactor = Redactor::new(ALL);
    let mut value = serde_json::json!({
        "text": "card 4111 1111 1111 1111, thanks",
        "words": [
            {"id": "a", "text": " card"},
            {"id": "b", "text": " 4111"},
            {"id": "c", "text": " 1111"},
            {"id": "d", "text": " 1111"},
            {"id": "e", "text": " 1111,"},
            {"id": "f", "text": " thanks"},
        ],
    });
    redactor.redact_json(&mut value);
    assert_eq!(value["text"], "card [CARD 1], thanks");
    let words: Vec<&str> = value["words"]
        .as_array()
        .unwrap()
        .iter()
        .map(|word| word["text"].as_str().unwrap())
        .collect();
    assert_eq!(words, [" card", " [CARD 1]", " ", " ", " ,", " thanks"]);
}

#[test]
fn a_value_put_back_is_hidden_again_without_the_words_that_named_it() {
    let mut redactor = Redactor::new(ALL).numbered_from(41);
    assert_eq!(
        redactor.redact("my password is hunter2"),
        "my password is [SECRET 41]"
    );
    let request = "call it [SECRET 41]";
    let put_back = redactor.labels_in(request);
    let mut answer = serde_json::json!([redactor.restore(request), "id-hunter2-1"]);
    assert_eq!(answer[0], "call it hunter2");
    redactor.redact_json_after(&mut answer, &put_back);
    assert_eq!(answer, serde_json::json!([request, "id-hunter2-1"]));

    assert_eq!(redactor.unknown_label(request), None);
    assert_eq!(
        redactor.unknown_label("[cpf 7]").as_deref(),
        Some("[CPF 7]")
    );
    redactor.redact("a note that says [CPF 7]");
    assert_eq!(redactor.unknown_label("[CPF 7]"), None);
}

#[test]
fn an_unreadable_setting_is_an_error() {
    assert_eq!(
        kinds_from_setting(None).unwrap(),
        [Kind::Cards, Kind::Documents, Kind::Secrets]
    );
    assert_eq!(
        kinds_from_setting(Some("[\"emails\"]")).unwrap(),
        [Kind::Emails]
    );
    assert_eq!(kinds_from_setting(Some("[]")).unwrap(), []);
    assert!(kinds_from_setting(Some("cards")).is_err());
}
