//! What Finale's instrument ids mean.
//!
//! A staff names its instrument by an id of Finale's registry, listed in
//! musxdom (see `docs/musx-import.md`). Only the ids that mean one row of the
//! table are here: any other, Blank Staff among them, says nothing.

use otofu_model::Instrument;

pub(crate) fn of(uuid: &str) -> Option<Instrument> {
    IDS.iter()
        .find(|(id, _)| *id == uuid)
        .map(|(_, instrument)| *instrument)
}

const IDS: &[(&str, Instrument)] = {
    use Instrument::*;
    &[
        ("7423e6af-ab6f-41a4-832f-ffc6453c6bb5", Piccolo),
        ("2575136d-9927-47bd-a727-f554c169257e", Flute),
        ("71d2b8ec-becd-42ef-b99f-ee9264db925d", AltoFlute),
        ("0057fd7f-aba1-4149-97b5-98fe8ca28993", SopranoRecorder),
        ("6b43616e-06ad-4397-9ca5-889dcbda20a9", AltoRecorder),
        ("172a455a-d1b9-4a03-aa80-c863d587f209", Oboe),
        ("e4fc7b0a-5cd3-445b-ae1f-776764513741", EnglishHorn),
        ("7e83467b-162e-4f30-b4a6-18a6d8beb202", ClarinetEFlat),
        ("a16af0c1-8df8-476d-8d74-0d6e1972846b", ClarinetBFlat),
        ("9d3e28eb-0640-41f7-9144-0fdef3046d7c", ClarinetA),
        ("40d3efff-30c3-4fd7-b830-03907360feed", BassClarinet),
        ("ec6fcc9b-d539-4a4a-a677-92a37298fec1", Bassoon),
        ("0d158020-9bf8-4d56-b62c-a6f0bf5f4ccf", Contrabassoon),
        ("ef0f2594-d57b-4cac-b351-f2f906538424", SopranoSax),
        ("4cb4cfa1-0b19-4053-8bf5-6b2cb0a2363b", AltoSax),
        ("7093ddd4-385c-481d-ab3d-39f03bc03b19", TenorSax),
        ("8f767980-0718-4154-a312-20f458ee2096", BaritoneSax),
        ("616b3bf9-58df-4b44-8339-9f66461ac910", Horn),
        ("6cc5f057-3980-4562-b9a4-257403d17e96", Horn),
        ("69e76d62-3913-4e4a-bb6f-6c05be22abf8", TrumpetBFlat),
        ("f0458710-e401-4a33-a9a7-bff5b24006df", TrumpetC),
        ("65df77cf-fc66-4211-83a3-606d15471281", Cornet),
        ("2597541f-c0b4-46a9-8295-9fc10323533f", Flugelhorn),
        ("157d105d-c3a4-49ab-98ab-2b46102aa3dc", Trombone),
        ("0456b832-8192-4e9c-8606-4983e3064abd", BassTrombone),
        ("c4b56ec1-51d3-4f98-b740-7d613dd893f9", Euphonium),
        ("9b2b7b02-f914-4e75-82d5-6fcc18843516", Tuba),
        ("059784fb-9d88-4a78-bd2d-09fe393496e5", Timpani),
        ("96f52b63-ae8e-4c17-838f-b6632ba07f15", Glockenspiel),
        ("7a92b859-e308-42da-b919-1ee2d74d1adb", Xylophone),
        ("42cdb691-a98e-46ea-a32b-4008734bc10f", Vibraphone),
        ("f55049de-c37e-42bd-a081-55abe1b6bfea", Marimba),
        ("ad1c30a7-bd96-420a-82a4-d45bad1cf265", TubularBells),
        (
            "65e80359-f9ee-4afc-8ba5-213187a1b5a4",
            Instrument::Percussion,
        ),
        ("a0445938-cf1d-45cb-97d2-faad040fd0ff", DrumSet),
        ("61131353-ade8-46e0-98fa-6c682ca1b5ae", Harp),
        ("776a2734-3f38-4cac-8fa2-90e62b368ec1", Piano),
        ("38cd3cd9-3160-4baa-9bfd-c2d9f353dafd", Piano),
        ("2827e1dc-72a3-4228-87fb-c0daee5ca2ad", Celesta),
        ("5f34a4c0-b181-4d6d-8475-725374517ac5", Harpsichord),
        ("723972d2-a005-492a-b92c-2cb1a6b3f21d", Organ),
        ("4b54f9c4-35e3-41f8-9a17-a8797df0f057", ElectricPiano),
        ("5e1996eb-40ab-4a92-9a0b-888b93a84c2c", Guitar),
        ("2f05a86f-3762-46c7-a7b3-ce74dad900c6", Guitar),
        ("c7b7154c-79f0-4924-8873-22c51e62bf7a", ElectricGuitar),
        ("c9f445ac-93b0-4007-9101-65a167d38dd5", ElectricBass),
        ("f78a8e99-4497-4318-9e68-861c3a5633e1", Ukulele),
        ("6059c5a2-4064-423a-9092-f329762aa9e1", Ukulele),
        ("07c18c13-4e71-40bb-932b-1f4433da67a7", Mandolin),
        ("3a3622cc-fc9a-42e0-a743-6b200dd8ce88", Voice),
        ("b35a14d8-c981-4b8a-a7e4-9a2f8f6be99a", Soprano),
        ("9b62dc60-4b05-41e1-9b4d-d8b7d19553d0", MezzoSoprano),
        ("ab3fc62c-9de9-4018-adf7-58a9d4441a1a", Alto),
        ("03844f81-9f10-431d-813c-659d7533b794", Tenor),
        ("6637f6a3-8f69-4dbf-9654-2287933ee7d3", Baritone),
        ("e9a8eb68-25a0-4c9b-81a1-6e0517ca15be", Bass),
        ("29d81c10-dfed-42e4-8d93-64af7d6d5689", Violin),
        ("992dcb2b-64a2-454b-b043-2a530d24fc18", Viola),
        ("33894688-c326-4f8f-b4e2-7a08745e7bcc", Cello),
        ("4924f736-97a2-443d-b386-03de2ae6a848", DoubleBass),
    ]
};
