fn digits(text: &str) -> Vec<u32> {
    text.chars().filter_map(|c| c.to_digit(10)).collect()
}

pub fn luhn(number: &str) -> bool {
    let digits = digits(number);
    digits.iter().any(|&d| d != 0)
        && digits
            .iter()
            .rev()
            .enumerate()
            .map(|(place, &digit)| match place % 2 {
                1 if digit > 4 => digit * 2 - 9,
                1 => digit * 2,
                _ => digit,
            })
            .sum::<u32>()
            % 10
            == 0
}

/// Whether a number has the first digits and length of a card in use.
pub fn card_shape(number: &str) -> bool {
    let prefix = |len: usize| number[..len.min(number.len())].parse::<u32>().unwrap_or(0);
    let (two, three, four) = (prefix(2), prefix(3), prefix(4));
    match number.len() {
        16 => matches!(two, 40..=69) || (2221..=2720).contains(&four) || two == 35 || two == 38,
        15 => two == 34 || two == 37,
        14 => two == 36 || two == 38 || two == 39 || (300..=305).contains(&three),
        13 => two / 10 == 4,
        17..=19 => two / 10 == 4 || two == 62 || two == 50 || (56..=69).contains(&two),
        _ => false,
    }
}

fn check_digit(values: &[u32], weights: impl Iterator<Item = u32>) -> u32 {
    let rest = values
        .iter()
        .zip(weights)
        .map(|(value, weight)| value * weight)
        .sum::<u32>()
        % 11;
    if rest < 2 { 0 } else { 11 - rest }
}

pub fn cpf(number: &str) -> bool {
    let d = digits(number);
    d.len() == 11
        && d.iter().any(|&digit| digit != d[0])
        && check_digit(&d[..9], (2..=10).rev()) == d[9]
        && check_digit(&d[..10], (2..=11).rev()) == d[10]
}

/// CNPJ, also the one with letters issued since July 2026: a character is worth its ASCII code
/// less 48, and the two check digits stay numeric.
pub fn cnpj(number: &str) -> bool {
    const WEIGHTS: [u32; 13] = [6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2];
    let d: Vec<u32> = number
        .bytes()
        .map(|byte| u32::from(byte).saturating_sub(48))
        .collect();
    d.len() == 14
        && number
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
        && d.iter().any(|&digit| digit != d[0])
        && check_digit(&d[..12], WEIGHTS[1..].iter().copied()) == d[12]
        && check_digit(&d[..13], WEIGHTS.iter().copied()) == d[13]
}

/// The length of an IBAN in each country that uses them (SWIFT's IBAN registry).
fn iban_length(country: &str) -> Option<usize> {
    Some(match country {
        "NO" => 15,
        "BE" => 16,
        "DK" | "FI" | "FO" | "GL" | "NL" => 18,
        "MK" | "SI" => 19,
        "AT" | "BA" | "EE" | "KZ" | "LT" | "LU" | "XK" => 20,
        "CH" | "CR" | "HR" | "LI" | "LV" => 21,
        "BG" | "BH" | "DE" | "GB" | "GE" | "IE" | "ME" | "RS" | "VA" => 22,
        "AE" | "GI" | "IL" | "IQ" | "TL" => 23,
        "AD" | "CZ" | "ES" | "MD" | "PK" | "RO" | "SA" | "SE" | "SK" | "TN" | "VG" => 24,
        "PT" | "ST" => 25,
        "IS" | "TR" => 26,
        "FR" | "GR" | "IT" | "MC" | "MR" | "SM" => 27,
        "AL" | "AZ" | "BY" | "CY" | "DO" | "GT" | "HU" | "LB" | "NI" | "PL" | "SV" => 28,
        "BR" | "EG" | "PS" | "QA" | "UA" => 29,
        "JO" | "KW" | "MU" => 30,
        "MT" | "SC" => 31,
        "LC" => 32,
        _ => return None,
    })
}

/// How many characters of `text`, letters and digits only, are a valid IBAN from its start.
pub fn iban(text: &str) -> Option<usize> {
    let length = iban_length(text.get(..2)?)?;
    let iban = text.get(..length)?;
    let mut rest = 0;
    for byte in iban[4..].bytes().chain(iban[..4].bytes()) {
        rest = match byte {
            b'0'..=b'9' => rest * 10 + u32::from(byte - b'0'),
            b'A'..=b'Z' => rest * 100 + u32::from(byte - b'A') + 10,
            _ => return None,
        } % 97;
    }
    (rest == 1).then_some(length)
}

pub fn ssn(number: &str) -> bool {
    number.len() == 9
        && !matches!(&number[..3], "000" | "666")
        && !number.starts_with('9')
        && &number[3..5] != "00"
        && &number[5..] != "0000"
}
