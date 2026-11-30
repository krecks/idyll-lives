//! Create-a-Sim data shapes and tables: a port of web/src/game/household.ts:12-157,194-236 (W0-012).

use crate::js::Record;
use crate::voices::VoiceChoice;
use serde::{Deserialize, Serialize};

/// Hairstyles (character parts `hair.<style>`), and bald. Serialised as the TS strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HairStyle {
    #[serde(rename = "short")]
    Short,
    #[serde(rename = "crop")]
    Crop,
    #[serde(rename = "layered")]
    Layered,
    #[serde(rename = "tousled")]
    Tousled,
    #[serde(rename = "sideSwept")]
    SideSwept,
    #[serde(rename = "afro")]
    Afro,
    #[serde(rename = "bob")]
    Bob,
    #[serde(rename = "long")]
    Long,
    #[serde(rename = "ponytail")]
    Ponytail,
    #[serde(rename = "braid")]
    Braid,
    #[serde(rename = "bun")]
    Bun,
    #[serde(rename = "none")]
    None,
}

/// `HAIR_STYLES`, in the TS order.
pub const HAIR_STYLES: [HairStyle; 12] = [
    HairStyle::Short,
    HairStyle::Crop,
    HairStyle::Layered,
    HairStyle::Tousled,
    HairStyle::SideSwept,
    HairStyle::Afro,
    HairStyle::Bob,
    HairStyle::Long,
    HairStyle::Ponytail,
    HairStyle::Braid,
    HairStyle::Bun,
    HairStyle::None,
];

/// `HAIR_LABELS`: each style with its label, in `HAIR_STYLES` order.
pub const HAIR_LABELS: [(HairStyle, &str); 12] = [
    (HairStyle::Short, "Parted"),
    (HairStyle::Crop, "Crop"),
    (HairStyle::Layered, "Layered"),
    (HairStyle::Tousled, "Tousled"),
    (HairStyle::SideSwept, "Side-swept"),
    (HairStyle::Afro, "Afro"),
    (HairStyle::Bob, "Bob"),
    (HairStyle::Long, "Long"),
    (HairStyle::Ponytail, "Ponytail"),
    (HairStyle::Braid, "Braid"),
    (HairStyle::Bun, "Buns"),
    (HairStyle::None, "Bald"),
];

/// A face of one's own: what a resident's face has more (to 1) or less (to -1) of than its family's shared
/// face. The character set's identity channels (`id.<name>` morphs), in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaceChannel {
    #[serde(rename = "jawWidth")]
    JawWidth,
    #[serde(rename = "jawSquare")]
    JawSquare,
    #[serde(rename = "chinLength")]
    ChinLength,
    #[serde(rename = "chinWidth")]
    ChinWidth,
    #[serde(rename = "cheekbones")]
    Cheekbones,
    #[serde(rename = "cheekFullness")]
    CheekFullness,
    #[serde(rename = "noseLength")]
    NoseLength,
    #[serde(rename = "noseWidth")]
    NoseWidth,
    #[serde(rename = "noseBridge")]
    NoseBridge,
    #[serde(rename = "browRidge")]
    BrowRidge,
    #[serde(rename = "eyeSpacing")]
    EyeSpacing,
    #[serde(rename = "eyeTilt")]
    EyeTilt,
    #[serde(rename = "eyeSize")]
    EyeSize,
    #[serde(rename = "mouthWidth")]
    MouthWidth,
    #[serde(rename = "lipFullness")]
    LipFullness,
    #[serde(rename = "faceLength")]
    FaceLength,
}

/// `FACE_CHANNELS`, in the TS order.
pub const FACE_CHANNELS: [FaceChannel; 16] = [
    FaceChannel::JawWidth,
    FaceChannel::JawSquare,
    FaceChannel::ChinLength,
    FaceChannel::ChinWidth,
    FaceChannel::Cheekbones,
    FaceChannel::CheekFullness,
    FaceChannel::NoseLength,
    FaceChannel::NoseWidth,
    FaceChannel::NoseBridge,
    FaceChannel::BrowRidge,
    FaceChannel::EyeSpacing,
    FaceChannel::EyeTilt,
    FaceChannel::EyeSize,
    FaceChannel::MouthWidth,
    FaceChannel::LipFullness,
    FaceChannel::FaceLength,
];

impl FaceChannel {
    /// The channel's name as the TS string (`id.<name>` morph, key of `Appearance.face`).
    pub fn name(self) -> &'static str {
        match self {
            FaceChannel::JawWidth => "jawWidth",
            FaceChannel::JawSquare => "jawSquare",
            FaceChannel::ChinLength => "chinLength",
            FaceChannel::ChinWidth => "chinWidth",
            FaceChannel::Cheekbones => "cheekbones",
            FaceChannel::CheekFullness => "cheekFullness",
            FaceChannel::NoseLength => "noseLength",
            FaceChannel::NoseWidth => "noseWidth",
            FaceChannel::NoseBridge => "noseBridge",
            FaceChannel::BrowRidge => "browRidge",
            FaceChannel::EyeSpacing => "eyeSpacing",
            FaceChannel::EyeTilt => "eyeTilt",
            FaceChannel::EyeSize => "eyeSize",
            FaceChannel::MouthWidth => "mouthWidth",
            FaceChannel::LipFullness => "lipFullness",
            FaceChannel::FaceLength => "faceLength",
        }
    }
}

/// One slider of the creator: a channel, its name and what its two ends are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceSlider {
    pub id: FaceChannel,
    pub label: &'static str,
    pub low: &'static str,
    pub high: &'static str,
}

/// A group of sliders as the creator shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FaceGroup {
    pub name: &'static str,
    pub channels: &'static [FaceSlider],
}

/// The creator's sliders, grouped as it shows them.
pub const FACE_GROUPS: [FaceGroup; 5] = [
    FaceGroup {
        name: "Jaw & chin",
        channels: &[
            FaceSlider {
                id: FaceChannel::FaceLength,
                label: "Face",
                low: "Short",
                high: "Long",
            },
            FaceSlider {
                id: FaceChannel::JawWidth,
                label: "Jaw",
                low: "Narrow",
                high: "Wide",
            },
            FaceSlider {
                id: FaceChannel::JawSquare,
                label: "Jaw line",
                low: "Soft",
                high: "Square",
            },
            FaceSlider {
                id: FaceChannel::ChinLength,
                label: "Chin",
                low: "Short",
                high: "Long",
            },
            FaceSlider {
                id: FaceChannel::ChinWidth,
                label: "Chin width",
                low: "Pointed",
                high: "Broad",
            },
        ],
    },
    FaceGroup {
        name: "Cheeks",
        channels: &[
            FaceSlider {
                id: FaceChannel::Cheekbones,
                label: "Cheekbones",
                low: "Flat",
                high: "High",
            },
            FaceSlider {
                id: FaceChannel::CheekFullness,
                label: "Cheeks",
                low: "Hollow",
                high: "Full",
            },
        ],
    },
    FaceGroup {
        name: "Nose",
        channels: &[
            FaceSlider {
                id: FaceChannel::NoseLength,
                label: "Nose",
                low: "Short",
                high: "Long",
            },
            FaceSlider {
                id: FaceChannel::NoseWidth,
                label: "Nose width",
                low: "Narrow",
                high: "Wide",
            },
            FaceSlider {
                id: FaceChannel::NoseBridge,
                label: "Bridge",
                low: "Low",
                high: "High",
            },
        ],
    },
    FaceGroup {
        name: "Eyes",
        channels: &[
            FaceSlider {
                id: FaceChannel::EyeSize,
                label: "Eyes",
                low: "Small",
                high: "Large",
            },
            FaceSlider {
                id: FaceChannel::EyeSpacing,
                label: "Spacing",
                low: "Close",
                high: "Wide",
            },
            FaceSlider {
                id: FaceChannel::EyeTilt,
                label: "Tilt",
                low: "Down",
                high: "Up",
            },
            FaceSlider {
                id: FaceChannel::BrowRidge,
                label: "Brow",
                low: "Soft",
                high: "Heavy",
            },
        ],
    },
    FaceGroup {
        name: "Mouth",
        channels: &[
            FaceSlider {
                id: FaceChannel::MouthWidth,
                label: "Mouth",
                low: "Narrow",
                high: "Wide",
            },
            FaceSlider {
                id: FaceChannel::LipFullness,
                label: "Lips",
                low: "Thin",
                high: "Full",
            },
        ],
    },
];

/// Opaque to the simulation; read by the renderer and UI.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Appearance {
    /// Outfit (top) colour.
    pub body: String,
    pub skin: String,
    pub hair: String,
    pub hair_style: HairStyle,
    /// Iris colour (missing in older saves: the renderer picks one from the Sim's id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<String>,
    /// Scale factor, 0.9..1.1.
    pub height: f64,
    /// Facial hair (bodies that have it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beard: Option<bool>,
    /// Garments (character part names) and their colours. Missing in older saves: picked from the Sim's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom_color: Option<String>,
    /// Shoe colour (missing: the shoes' own colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoes_color: Option<String>,
    /// Build, slim 0.85 .. broad 1.2 (missing in older saves: 1). After the garments: the key order a random look is
    /// made in (`household.ts` `randomLook`), which `JSON.stringify` of a town's households keeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<f64>,
    /// Optional model key overriding `model.sim`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The hair colour before age greyed it (`hair` is what's shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair_base: Option<String>,
    /// Life stage id (content `life.stages`; set when shown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// Body and head size for the life stage (set when shown), for bodies without one made for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_scale: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_head: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_stoop: Option<f64>,
    /// A voice chosen in the creator; missing: the voice made from the id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<VoiceChoice>,
    /// The face of their own (`FACE_CHANNELS`: channel -> -1..1, 0 or missing: as the shared face has it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<Record<f64>>,
}

/// A job: a career track and a grade, 0 the first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub career: String,
    pub level: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimDraft {
    /// Stable id while editing (members can be reordered or removed).
    pub uid: String,
    pub name: String,
    pub gender: String,
    /// Genders this Sim is romantically attracted to.
    pub attracted_to: Vec<String>,
    pub appearance: Appearance,
    pub traits: Vec<String>,
    pub perks: Vec<String>,
    /// Age in years.
    pub age: f64,
    /// Their job: settled grown-ups have one; none for a child or a newcomer who hasn't found work yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<Job>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bond {
    pub a: String,
    pub b: String,
    /// Key into the content's bond presets (roommates, friends, partners, ...).
    pub preset: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HouseholdDraft {
    pub name: String,
    pub members: Vec<SimDraft>,
    pub bonds: Vec<Bond>,
}

/// A Sim as the simulation's lot/town file expects it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimSpawn {
    pub name: String,
    pub gender: String,
    pub attracted_to: Vec<String>,
    pub household: f64,
    pub appearance: Appearance,
    pub traits: Vec<String>,
    pub perks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<f64>,
    pub x: f64,
    pub z: f64,
}

#[cfg(test)]
mod tests {
    use super::*;

    // not ported: no TS test covers these shapes; one round trip of a draft instead.
    #[test]
    fn draft_round_trips() {
        let json = r##"{"name":"Ash","members":[{"uid":"u1","name":"Kim","gender":"f","attractedTo":["m"],"appearance":{"body":"#fff","skin":"#eee","hair":"#000","hairStyle":"sideSwept","height":1,"voice":{"pitch":1.1},"face":{"jawWidth":0.5,"eyeTilt":-0.25}},"traits":["kind"],"perks":[],"age":31,"job":{"career":"cook","level":0}}],"bonds":[{"a":"u1","b":"u2","preset":"friends"}]}"##;
        let draft: HouseholdDraft = serde_json::from_str(json).unwrap();
        assert_eq!(draft.members[0].appearance.hair_style, HairStyle::SideSwept);
        assert_eq!(crate::js::stringify(&draft), json);
    }

    #[test]
    fn tables_line_up() {
        assert_eq!(HAIR_STYLES.len(), HAIR_LABELS.len());
        assert_eq!(
            FACE_GROUPS.iter().map(|g| g.channels.len()).sum::<usize>(),
            FACE_CHANNELS.len()
        );
        assert_eq!(FaceChannel::FaceLength.name(), "faceLength");
    }
}
