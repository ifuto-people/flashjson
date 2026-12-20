pub fn is_iso3166_alpha2(code: &str) -> bool {
    code.len() == 2 && COUNTRIES.split_whitespace().any(|c| c == code)
}

pub fn is_iso4217(code: &str) -> bool {
    code.len() == 3 && CURRENCIES.split_whitespace().any(|c| c == code)
}

pub fn iban_length(country: &str) -> Option<usize> {
    Some(match country {
        "AL" => 28,
        "AD" => 24,
        "AT" => 20,
        "AZ" => 28,
        "BH" => 22,
        "BY" => 28,
        "BE" => 16,
        "BA" => 20,
        "BR" => 29,
        "BG" => 22,
        "CR" => 22,
        "HR" => 21,
        "CY" => 28,
        "CZ" => 24,
        "DK" => 18,
        "DO" => 28,
        "EG" => 29,
        "SV" => 28,
        "EE" => 20,
        "FO" => 18,
        "FI" => 18,
        "FR" => 27,
        "GE" => 22,
        "DE" => 22,
        "GI" => 23,
        "GR" => 27,
        "GL" => 18,
        "GT" => 28,
        "HU" => 28,
        "IS" => 26,
        "IQ" => 23,
        "IE" => 22,
        "IL" => 23,
        "IT" => 27,
        "JO" => 30,
        "KZ" => 20,
        "XK" => 20,
        "KW" => 30,
        "LV" => 21,
        "LB" => 28,
        "LI" => 21,
        "LT" => 20,
        "LU" => 20,
        "MT" => 31,
        "MR" => 27,
        "MU" => 30,
        "MD" => 24,
        "MC" => 27,
        "ME" => 22,
        "NL" => 18,
        "NO" => 15,
        "PK" => 24,
        "PS" => 29,
        "PL" => 28,
        "PT" => 25,
        "QA" => 29,
        "RO" => 24,
        "LC" => 32,
        "SM" => 27,
        "SA" => 24,
        "RS" => 22,
        "SC" => 31,
        "ES" => 24,
        "SE" => 24,
        "CH" => 21,
        "TN" => 24,
        "TR" => 26,
        "UA" => 29,
        "AE" => 23,
        "GB" => 22,
        "VA" => 22,
        "VG" => 24,
        _ => return None,
    })
}

pub fn known_unit(name: &str) -> bool {
    matches!(
        name,
        "ms" | "s"
            | "us"
            | "ns"
            | "min"
            | "h"
            | "d"
            | "m"
            | "km"
            | "cm"
            | "mm"
            | "kg"
            | "g"
            | "mg"
            | "B"
            | "KB"
            | "MB"
            | "GB"
            | "TB"
            | "bps"
            | "Hz"
            | "kHz"
            | "MHz"
            | "GHz"
            | "V"
            | "A"
            | "W"
            | "J"
            | "N"
            | "Pa"
            | "K"
            | "C"
            | "mol"
            | "rad"
            | "deg"
            | "px"
            | "percent"
            | "%"
            | "KiB"
            | "MiB"
            | "GiB"
            | "TiB"
            | "t"
            | "F"
            | "mg/dL"
            | "mmol/L"
            | "mmHg"
            | "bpm"
    )
}

pub fn unit_dimension(name: &str) -> Option<&'static str> {
    Some(match name {
        "ns" | "us" | "ms" | "s" | "min" | "h" | "d" => "time",
        "B" | "KB" | "MB" | "GB" | "TB" | "KiB" | "MiB" | "GiB" | "TiB" => "data",
        "mm" | "cm" | "m" | "km" => "length",
        "mg" | "g" | "kg" | "t" => "mass",
        "C" | "F" | "K" => "temperature",
        "deg" | "rad" => "angle",
        "mg/dL" | "mmol/L" => "concentration",
        "mmHg" => "pressure",
        "bpm" | "Hz" | "kHz" | "MHz" | "GHz" => "frequency",
        "%" | "percent" => "ratio",
        "bps" => "bitrate",
        "px" => "pixel",
        "V" => "voltage",
        "A" => "current",
        "W" => "power",
        "J" => "energy",
        "N" => "force",
        "Pa" => "pressure",
        "mol" => "amount",
        _ => return None,
    })
}

const COUNTRIES: &str = "\
AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ \
BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ \
CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ \
DE DJ DK DM DO DZ \
EC EE EG EH ER ES ET \
FI FJ FK FM FO FR \
GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY \
HK HM HN HR HT HU \
ID IE IL IM IN IO IQ IR IS IT \
JE JM JO JP \
KE KG KH KI KM KN KP KR KW KY KZ \
LA LB LC LI LK LR LS LT LU LV LY \
MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ \
NA NC NE NF NG NI NL NO NP NR NU NZ \
OM \
PA PE PF PG PH PK PL PM PN PR PS PT PW PY \
QA \
RE RO RS RU RW \
SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ \
TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ \
UA UG UM US UY UZ \
VA VC VE VG VI VN VU \
WF WS \
YE YT \
ZA ZM ZW";

const CURRENCIES: &str = "\
AED AFN ALL AMD ANG AOA ARS AUD AWG AZN \
BAM BBD BDT BGN BHD BIF BMD BND BOB BRL BSD BTN BWP BYN BZD \
CAD CDF CHF CLP CNY COP CRC CUP CVE CZK \
DJF DKK DOP DZD \
EGP ERN ETB EUR \
FJD FKP \
GBP GEL GHS GIP GMD GNF GTQ GYD \
HKD HNL HTG HUF \
IDR ILS INR IQD IRR ISK \
JMD JOD JPY \
KES KGS KHR KMF KPW KRW KWD KYD KZT \
LAK LBP LKR LRD LSL LYD \
MAD MDL MGA MKD MMK MNT MOP MRU MUR MVR MWK MXN MYR MZN \
NAD NGN NIO NOK NPR NZD \
OMR \
PAB PEN PGK PHP PKR PLN PYG \
QAR \
RON RSD RUB RWF \
SAR SBD SCR SDG SEK SGD SHP SLE SOS SRD SSP STN SYP SZL \
THB TJS TMT TND TOP TRY TTD TWD TZS \
UAH UGX USD UYU UZS \
VES VND VUV \
WST \
XAF XAG XAU XCD XDR XOF XPF XXX \
YER \
ZAR ZMW ZWL";
