//! Letters with a mark, taken apart and put together: for keys that type only the mark, and for the font.

/// The mark as a combining character, and pairs of a letter and the same letter with the mark
const PAIRS: [(char, &str); 14] = [
    ('\u{300}', "AÀEÈIÌNǸOÒUÙWẀYỲaàeèiìnǹoòuùwẁyỳ"),
    ('\u{301}', "AÁCĆEÉGǴIÍKḰLĹMḾNŃOÓPṔRŔSŚUÚWẂYÝZŹaácćeégǵiíkḱlĺmḿnńoópṕrŕsśuúwẃyýzź"),
    ('\u{302}', "AÂCĈEÊGĜHĤIÎJĴOÔSŜUÛWŴYŶZẐaâcĉeêgĝhĥiîjĵoôsŝuûwŵyŷzẑ"),
    ('\u{303}', "AÃEẼIĨNÑOÕUŨVṼYỸaãeẽiĩnñoõuũvṽyỹ"),
    ('\u{304}', "AĀEĒGḠIĪOŌUŪYȲaāeēgḡiīoōuūyȳ"),
    ('\u{306}', "AĂEĔGĞIĬOŎUŬaăeĕgğiĭoŏuŭ"),
    ('\u{307}', "AȦBḂCĊDḊEĖFḞGĠHḢIİMṀNṄOȮPṖRṘSṠTṪWẆXẊYẎZŻaȧbḃcċdḋeėfḟgġhḣmṁnṅoȯpṗrṙsṡtṫwẇxẋyẏzż"),
    ('\u{308}', "AÄEËHḦIÏOÖUÜWẄXẌYŸaäeëhḧiïoötẗuüwẅxẍyÿ"),
    ('\u{30a}', "AÅUŮaåuůwẘyẙ"),
    ('\u{30b}', "OŐUŰoőuű"),
    ('\u{30c}', "AǍCČDĎEĚGǦHȞIǏKǨLĽNŇOǑRŘSŠTŤUǓZŽaǎcčdďeěgǧhȟiǐjǰkǩlľnňoǒrřsštťuǔzž"),
    ('\u{326}', "SȘTȚsștț"),
    ('\u{327}', "CÇDḐEȨGĢHḨKĶLĻNŅRŖSŞTŢcçdḑeȩgģhḩkķlļnņrŗsştţ"),
    ('\u{328}', "AĄEĘIĮOǪUŲaąeęiįoǫuų"),
];

fn pairs(text: &str) -> impl Iterator<Item = (char, char)> + '_ {
    text.chars().step_by(2).zip(text.chars().skip(1).step_by(2))
}

/// `e` and an acute accent are `é`
pub fn join(letter: char, mark: char) -> Option<char> {
    let (_, text) = PAIRS.iter().find(|(m, _)| *m == mark)?;
    pairs(text).find(|(l, _)| *l == letter).map(|(_, whole)| whole)
}

/// `é` is `e` and an acute accent
pub fn split(whole: char) -> Option<(char, char)> {
    if whole.is_ascii() {
        return None;
    }
    PAIRS.iter().find_map(|(mark, text)| pairs(text).find(|(_, w)| *w == whole).map(|(letter, _)| (letter, *mark)))
}

/// The mark when it stands alone, as a keyboard types it before a space
#[cfg(all(unix, not(target_vendor = "apple")))]
pub fn alone(mark: char) -> char {
    match mark {
        '\u{300}' => '`',
        '\u{301}' => '´',
        '\u{302}' => '^',
        '\u{303}' => '~',
        '\u{304}' => '¯',
        '\u{306}' => '˘',
        '\u{307}' => '˙',
        '\u{308}' => '¨',
        '\u{30a}' => '°',
        '\u{30b}' => '˝',
        '\u{30c}' => 'ˇ',
        '\u{326}' => ',',
        '\u{327}' => '¸',
        '\u{328}' => '˛',
        other => other,
    }
}
