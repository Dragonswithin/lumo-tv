// SPDX-License-Identifier: GPL-2.0-or-later
//! The clocks of the world, by the names of places that everybody knows.
//!
//! A row stands for all places whose clocks always show the same. There are far fewer
//! different clocks than places, so a person chooses first a part of the world and then a
//! row. Phones have all rows in one list. The settings keep the name of a row, so a name
//! should not change.
//!
//! The rows are in order from west to east. Some clocks have more than one row, because
//! people look for them in more than one place.
//!
//! The line of a row comes from the zone database of the IANA
//! (https://www.iana.org/time-zones), which is in the public domain. `tools/sources.lock`
//! names the release. Beside it is a place of the database whose clocks go in this way, for a
//! browser, which has rules of its own. It is a name that the database already had in 2018, because
//! the original's browser knows no later one, and not always a place of the row: that browser and
//! Lumo's engine have older rules for some, such as Vancouver. The test in `tests/database.rs` compares all rows with it, and its
//! header says how to renew them.
use super::Rule;
use crate::language;
use std::ops::Range;

/// The word for a TV that does not know where it is.
const NOT_SET: &str = "Not Set";

/// A part of the world.
pub struct Part {
    pub name: &'static str,
    /// Where its borders are.
    pub about: &'static str,
    zones: &'static [Zone],
}

pub struct Zone {
    pub name: &'static str,
    /// A place of the zone database with this clock.
    id: &'static str,
    line: &'static str,
    /// More places with the same clock. May be empty.
    places: &'static str,
}

const fn zone(
    name: &'static str,
    id: &'static str,
    line: &'static str,
    places: &'static str,
) -> Zone {
    Zone {
        name,
        id,
        line,
        places,
    }
}

pub static PARTS: [Part; 7] = [
    Part {
        name: "North America",
        about: "Canada, the United States, Mexico and Greenland.",
        zones: &NORTH_AMERICA,
    },
    Part {
        name: "South America",
        about: "Also Central America and the islands of the Caribbean.",
        zones: &SOUTH_AMERICA,
    },
    Part {
        name: "Europe",
        about: "Also Iceland, Turkey, Cyprus and the west of Russia.",
        zones: &EUROPE,
    },
    Part {
        name: "Africa",
        about: "Also its islands.",
        zones: &AFRICA,
    },
    Part {
        name: "Middle East",
        about: "From Lebanon to Iran and Oman.",
        zones: &MIDDLE_EAST,
    },
    Part {
        name: "Asia",
        about: "From the Caucasus to Japan. Also the east of Russia.",
        zones: &ASIA,
    },
    Part {
        name: "Australia and Pacific",
        about: "Also New Zealand and the islands.",
        zones: &PACIFIC,
    },
];

static NORTH_AMERICA: [Zone; 20] = [
    zone("Hawaii", "Pacific/Honolulu", "HST10", "Honolulu, Hilo"),
    zone(
        "Aleutian Islands",
        "America/Adak",
        "HST10HDT,M3.2.0,M11.1.0",
        "Adak",
    ),
    zone(
        "Alaska",
        "America/Anchorage",
        "AKST9AKDT,M3.2.0,M11.1.0",
        "Anchorage, Juneau, Fairbanks, Nome",
    ),
    zone(
        "Pacific Time",
        "America/Los_Angeles",
        "PST8PDT,M3.2.0,M11.1.0",
        "Los Angeles, San Francisco, Seattle, Las Vegas, Tijuana",
    ),
    zone("Arizona", "America/Phoenix", "MST7", "Phoenix, Tucson"),
    zone(
        "British Columbia",
        "America/Phoenix",
        "MST7",
        "Vancouver, Victoria, Whitehorse",
    ),
    zone(
        "Sonora, Sinaloa",
        "America/Hermosillo",
        "MST7",
        "Hermosillo, Culiacán, Mazatlán, La Paz",
    ),
    zone(
        "Mountain Time",
        "America/Denver",
        "MST7MDT,M3.2.0,M11.1.0",
        "Denver, Salt Lake City, Boise, El Paso, Ciudad Juárez",
    ),
    zone(
        "Alberta",
        "America/Regina",
        "CST6",
        "Calgary, Edmonton, Yellowknife",
    ),
    zone(
        "Saskatchewan",
        "America/Regina",
        "CST6",
        "Regina, Saskatoon",
    ),
    zone(
        "Mexico City",
        "America/Guatemala",
        "CST6",
        "Guadalajara, Monterrey, Mérida, Chihuahua",
    ),
    zone(
        "Central Time",
        "America/Chicago",
        "CST6CDT,M3.2.0,M11.1.0",
        "Chicago, Dallas, Houston, New Orleans, Minneapolis",
    ),
    zone("Manitoba", "America/Panama", "EST5", "Winnipeg"),
    zone(
        "Cancún",
        "America/Cancun",
        "EST5",
        "Playa del Carmen, Cozumel, Chetumal",
    ),
    zone(
        "Eastern Time",
        "America/New_York",
        "EST5EDT,M3.2.0,M11.1.0",
        "New York, Miami, Atlanta, Detroit, Toronto, Montréal",
    ),
    zone(
        "Puerto Rico",
        "America/Puerto_Rico",
        "AST4",
        "San Juan, Ponce, U.S. Virgin Islands, Blanc-Sablon",
    ),
    zone(
        "Atlantic Time",
        "America/Halifax",
        "AST4ADT,M3.2.0,M11.1.0",
        "Halifax, Moncton, Charlottetown, Bermuda",
    ),
    zone(
        "Newfoundland",
        "America/St_Johns",
        "NST3:30NDT,M3.2.0,M11.1.0",
        "St. John’s",
    ),
    zone(
        "Saint-Pierre",
        "America/Miquelon",
        "<-03>3<-02>,M3.2.0,M11.1.0",
        "Miquelon",
    ),
    zone(
        "Greenland",
        "America/Godthab",
        "<-02>2<-01>,M3.5.0/-1,M10.5.0/0",
        "Nuuk",
    ),
];

static SOUTH_AMERICA: [Zone; 11] = [
    zone(
        "Guatemala, Managua",
        "America/Guatemala",
        "CST6",
        "San José, San Salvador, Tegucigalpa, Belize, Galápagos",
    ),
    zone(
        "Easter Island",
        "Pacific/Easter",
        "<-06>6<-05>,M9.1.6/22,M4.1.6/22",
        "Hanga Roa",
    ),
    zone(
        "Bogotá, Lima",
        "America/Bogota",
        "<-05>5",
        "Panama City, Quito, Guayaquil, Kingston, Cayman Islands",
    ),
    zone(
        "Cuba",
        "America/Havana",
        "CST5CDT,M3.2.0/0,M11.1.0/1",
        "Havana",
    ),
    zone(
        "Haiti, Bahamas",
        "America/Port-au-Prince",
        "EST5EDT,M3.2.0,M11.1.0",
        "Port-au-Prince, Nassau, Turks and Caicos Islands",
    ),
    zone(
        "Santo Domingo",
        "America/Santo_Domingo",
        "AST4",
        "Barbados, Martinique, Guadeloupe, Port of Spain, Curaçao, Aruba",
    ),
    zone(
        "Caracas, La Paz",
        "America/Caracas",
        "<-04>4",
        "Georgetown, Manaus, Porto Velho, Boa Vista, Cuiabá",
    ),
    zone(
        "Chile",
        "America/Santiago",
        "<-04>4<-03>,M9.1.6/24,M4.1.6/24",
        "Santiago, Valparaíso, Concepción",
    ),
    zone(
        "Buenos Aires",
        "America/Argentina/Buenos_Aires",
        "<-03>3",
        "Córdoba, Montevideo, Asunción, Punta Arenas",
    ),
    zone(
        "São Paulo",
        "America/Fortaleza",
        "<-03>3",
        "Rio de Janeiro, Brasília, Recife, Fortaleza",
    ),
    zone(
        "Fernando de Noronha",
        "America/Noronha",
        "<-02>2",
        "South Georgia",
    ),
];

static EUROPE: [Zone; 8] = [
    zone(
        "Azores",
        "Atlantic/Azores",
        "<-01>1<+00>,M3.5.0/0,M10.5.0/1",
        "Ponta Delgada",
    ),
    zone("Iceland", "Atlantic/Reykjavik", "GMT0", "Reykjavík"),
    zone(
        "London, Dublin",
        "Europe/London",
        "GMT0BST,M3.5.0/1,M10.5.0",
        "Edinburgh, Lisbon, Porto, Faroe Islands, Canary Islands",
    ),
    zone(
        "Paris, Berlin, Madrid",
        "Europe/Paris",
        "CET-1CEST,M3.5.0,M10.5.0/3",
        "Rome, Vienna, Zürich, Amsterdam, Brussels, Stockholm, Prague, Warsaw, Budapest",
    ),
    zone(
        "Athens, Helsinki, Kyiv",
        "Europe/Athens",
        "EET-2EEST,M3.5.0/3,M10.5.0/4",
        "Bucharest, Sofia, Riga, Vilnius, Tallinn, Chisinau, Nicosia",
    ),
    zone("Kaliningrad", "Europe/Kaliningrad", "EET-2", ""),
    zone(
        "Istanbul, Moscow",
        "Europe/Istanbul",
        "<+03>-3",
        "Ankara, Minsk, Saint Petersburg, Volgograd",
    ),
    zone(
        "Samara",
        "Europe/Samara",
        "<+04>-4",
        "Saratov, Ulyanovsk, Astrakhan",
    ),
];

static AFRICA: [Zone; 7] = [
    zone("Cape Verde", "Atlantic/Cape_Verde", "<-01>1", "Praia"),
    zone(
        "Casablanca, Accra",
        "Africa/Abidjan",
        "GMT0",
        "Dakar, Abidjan, Bamako, Nouakchott, Conakry, Monrovia",
    ),
    zone(
        "Lagos, Algiers",
        "Africa/Lagos",
        "WAT-1",
        "Kinshasa, Tunis, Luanda, Douala, Libreville, Niamey",
    ),
    zone(
        "Cairo",
        "Africa/Cairo",
        "EET-2EEST,M4.5.5/0,M10.5.4/24",
        "Alexandria",
    ),
    zone(
        "Johannesburg",
        "Africa/Johannesburg",
        "CAT-2",
        "Cape Town, Harare, Lusaka, Maputo, Windhoek, Khartoum, Tripoli",
    ),
    zone(
        "Nairobi, Addis Ababa",
        "Africa/Nairobi",
        "EAT-3",
        "Kampala, Dar es Salaam, Mogadishu, Antananarivo",
    ),
    zone(
        "Mauritius, Seychelles",
        "Indian/Mauritius",
        "<+04>-4",
        "Réunion",
    ),
];

static MIDDLE_EAST: [Zone; 6] = [
    zone(
        "Jerusalem, Tel Aviv",
        "Asia/Jerusalem",
        "IST-2IDT,M3.4.4/26,M10.5.0",
        "Haifa",
    ),
    zone(
        "Gaza, Hebron",
        "Asia/Gaza",
        "EET-2EEST,M3.4.4/50,M10.4.4/50",
        "Ramallah",
    ),
    zone(
        "Lebanon",
        "Asia/Beirut",
        "EET-2EEST,M3.5.0/0,M10.5.0/0",
        "Beirut",
    ),
    zone(
        "Riyadh, Baghdad",
        "Asia/Riyadh",
        "<+03>-3",
        "Amman, Kuwait, Doha, Bahrain, Damascus, Aden",
    ),
    zone("Tehran", "Asia/Tehran", "<+0330>-3:30", "Isfahan, Mashhad"),
    zone("Dubai, Muscat", "Asia/Dubai", "<+04>-4", "Abu Dhabi"),
];

static ASIA: [Zone; 13] = [
    zone("Baku, Tbilisi, Yerevan", "Asia/Baku", "<+04>-4", ""),
    zone("Kabul", "Asia/Kabul", "<+0430>-4:30", "Herat, Kandahar"),
    zone(
        "Karachi, Tashkent",
        "Asia/Karachi",
        "PKT-5",
        "Lahore, Islamabad, Almaty, Dushanbe, Yekaterinburg, Maldives",
    ),
    zone(
        "Delhi, Mumbai",
        "Asia/Kolkata",
        "IST-5:30",
        "Bengaluru, Chennai, Kolkata, Hyderabad, Colombo",
    ),
    zone("Nepal", "Asia/Kathmandu", "<+0545>-5:45", "Kathmandu"),
    zone(
        "Dhaka, Omsk",
        "Asia/Dhaka",
        "<+06>-6",
        "Chittagong, Bishkek, Thimphu, Urumqi",
    ),
    zone(
        "Myanmar",
        "Asia/Yangon",
        "<+0630>-6:30",
        "Yangon, Mandalay, Cocos Islands",
    ),
    zone(
        "Bangkok, Jakarta",
        "Asia/Bangkok",
        "<+07>-7",
        "Hanoi, Ho Chi Minh City, Phnom Penh, Vientiane, Novosibirsk, Krasnoyarsk",
    ),
    zone(
        "Beijing, Singapore",
        "Asia/Shanghai",
        "CST-8",
        "Shanghai, Hong Kong, Taipei, Manila, Kuala Lumpur, Irkutsk, Ulaanbaatar",
    ),
    zone(
        "Tokyo, Seoul",
        "Asia/Tokyo",
        "JST-9",
        "Osaka, Busan, Pyongyang, Yakutsk, Chita, Dili",
    ),
    zone("Vladivostok", "Asia/Vladivostok", "<+10>-10", "Khabarovsk"),
    zone("Magadan, Sakhalin", "Asia/Magadan", "<+11>-11", ""),
    zone(
        "Kamchatka",
        "Asia/Kamchatka",
        "<+12>-12",
        "Petropavlovsk, Anadyr",
    ),
];

static PACIFIC: [Zone; 21] = [
    zone(
        "Perth",
        "Australia/Perth",
        "AWST-8",
        "Bunbury, Kalgoorlie, Broome",
    ),
    zone("Eucla", "Australia/Eucla", "<+0845>-8:45", ""),
    zone("Palau", "Pacific/Palau", "<+09>-9", "Koror"),
    zone("Darwin", "Australia/Darwin", "ACST-9:30", "Alice Springs"),
    zone(
        "Adelaide",
        "Australia/Adelaide",
        "ACST-9:30ACDT,M10.1.0,M4.1.0/3",
        "Broken Hill",
    ),
    zone(
        "Brisbane",
        "Australia/Brisbane",
        "AEST-10",
        "Gold Coast, Townsville, Cairns",
    ),
    zone(
        "Sydney, Melbourne",
        "Australia/Sydney",
        "AEST-10AEDT,M10.1.0,M4.1.0/3",
        "Canberra, Hobart, Newcastle",
    ),
    zone(
        "Guam",
        "Pacific/Guam",
        "ChST-10",
        "Saipan, Chuuk, Port Moresby",
    ),
    zone(
        "Lord Howe Island",
        "Australia/Lord_Howe",
        "<+1030>-10:30<+11>-11,M10.1.0,M4.1.0",
        "",
    ),
    zone(
        "New Caledonia",
        "Pacific/Noumea",
        "<+11>-11",
        "Nouméa, Vanuatu, Solomon Islands, Pohnpei, Bougainville",
    ),
    zone(
        "Norfolk Island",
        "Pacific/Norfolk",
        "<+11>-11<+12>,M10.1.0,M4.1.0/3",
        "",
    ),
    zone(
        "Fiji, Marshall Islands",
        "Pacific/Tarawa",
        "<+12>-12",
        "Suva, Majuro, Tarawa, Nauru, Tuvalu",
    ),
    zone(
        "New Zealand",
        "Pacific/Auckland",
        "NZST-12NZDT,M9.5.0,M4.1.0/3",
        "Auckland, Wellington, Christchurch",
    ),
    zone(
        "Chatham Islands",
        "Pacific/Chatham",
        "<+1245>-12:45<+1345>,M9.5.0/2:45,M4.1.0/3:45",
        "",
    ),
    zone(
        "Samoa, Tonga",
        "Pacific/Fakaofo",
        "<+13>-13",
        "Apia, Tokelau",
    ),
    zone(
        "Kiritimati",
        "Pacific/Kiritimati",
        "<+14>-14",
        "Line Islands",
    ),
    zone(
        "American Samoa",
        "Pacific/Pago_Pago",
        "SST11",
        "Pago Pago, Niue, Midway",
    ),
    zone(
        "Tahiti, Cook Islands",
        "Pacific/Tahiti",
        "<-10>10",
        "Papeete, Rarotonga",
    ),
    zone(
        "Marquesas Islands",
        "Pacific/Marquesas",
        "<-0930>9:30",
        "Nuku Hiva",
    ),
    zone("Gambier Islands", "Pacific/Gambier", "<-09>9", "Mangareva"),
    zone("Pitcairn Islands", "Pacific/Pitcairn", "<-08>8", ""),
];

/// How many values the setting has.
const COUNT: usize = {
    let (mut count, mut part) = (1, 0);
    while part < PARTS.len() {
        count += PARTS[part].zones.len();
        part += 1;
    }
    count
};

/// The words of the setting `settings::time::TIME_ZONE`: first that there is no zone, then
/// all rows.
pub static NAMES: [&str; COUNT] = {
    let mut names = [NOT_SET; COUNT];
    let (mut next, mut part) = (1, 0);
    while part < PARTS.len() {
        let (zones, mut row) = (PARTS[part].zones, 0);
        while row < zones.len() {
            names[next] = zones[row].name;
            next += 1;
            row += 1;
        }
        part += 1;
    }
    names
};

impl Part {
    /// The values that the setting has for its zones.
    pub fn values(&self) -> Range<i16> {
        let before = PARTS.iter().take_while(|part| part.name != self.name);
        let first = 1 + before.map(|part| part.zones.len()).sum::<usize>();
        first as i16..(first + self.zones.len()) as i16
    }
}

/// The zone for a value of the setting.
pub fn find(value: i16) -> Option<&'static Zone> {
    let place = usize::try_from(value).ok()?.checked_sub(1)?;
    PARTS.iter().flat_map(|part| part.zones).nth(place)
}

impl Zone {
    /// How its clocks go. Every line can be read, which a test proves.
    pub fn rule(&self) -> Option<Rule> {
        Rule::read(self.line)
    }

    /// The same in the words of POSIX, for a program with a clock of its own.
    pub fn line(&self) -> &'static str {
        self.line
    }

    /// Its name for a browser.
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Where it is, and what the time that is there now does not show.
    pub fn about(&self) -> String {
        let summer = match self.rule() {
            Some(rule) if rule.has_summer() => "Has daylight saving time.",
            _ => "Has no daylight saving time.",
        };
        let summer = language::say(summer);
        match self.places {
            "" => summer.into(),
            places => format!("{}. {summer}", language::place(places)),
        }
    }
}

#[cfg(test)]
mod tests;
