//! The signing devices Talia Desktop knows, in one place (decided
//! 2026-11-30, the iPhone app's `deviceKinds` and `deviceSteps`): every list
//! of devices, every drawing and every guide reads this, so a device added
//! here is listed, drawn and guided everywhere.
//!
//! Pure: names, which drawing a model has, the steps a device asks before
//! and for a job, and the words of each step.

use liana_i18n::t;

/// A maker, as a person says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Brand {
    Ledger,
    BitBox,
    Coldcard,
    Jade,
    Specter,
    /// Talks by QR codes alone, both ways: never plugged in.
    Krux,
}

/// A product. `Ledger` is a Ledger whose model is not known: it is drawn as
/// a plain slab and never offered in a list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Model {
    LedgerGen5,
    LedgerFlex,
    LedgerStax,
    LedgerNanoX,
    LedgerNanoSPlus,
    Ledger,
    BitBoxNova,
    BitBox02,
    Coldcard,
    Jade,
    Specter,
    Krux,
}

/// The drawings there are. A model without one is guided in words alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Drawing {
    Gen5,
    Flex,
    Stax,
    NanoX,
    /// The Nano X's stick with its two buttons on the top edge.
    NanoSPlus,
    Nova,
    /// A Ledger of unknown model: a body, a pale screen and the words every
    /// Ledger shows at that moment.
    Slab,
}

/// Every model a "Which device?" list offers, in the order it shows them.
pub const MODELS: [Model; 11] = [
    Model::LedgerGen5,
    Model::LedgerFlex,
    Model::LedgerStax,
    Model::LedgerNanoX,
    Model::LedgerNanoSPlus,
    Model::BitBoxNova,
    Model::BitBox02,
    Model::Coldcard,
    Model::Jade,
    Model::Specter,
    Model::Krux,
];

/// The brands, in the order a list shows them.
pub const BRANDS: [Brand; 6] = [
    Brand::Ledger,
    Brand::BitBox,
    Brand::Coldcard,
    Brand::Jade,
    Brand::Specter,
    Brand::Krux,
];

impl Brand {
    /// The device as a sentence names it: "on the Ledger".
    pub fn name(self) -> &'static str {
        match self {
            Brand::Ledger => "Ledger",
            Brand::BitBox => "BitBox",
            Brand::Coldcard => "Coldcard",
            Brand::Jade => "Jade",
            Brand::Specter => "Specter",
            Brand::Krux => "Krux",
        }
    }

    /// The brand as its row names it.
    pub fn title(self) -> &'static str {
        match self {
            Brand::Jade => "Blockstream Jade",
            Brand::Specter => "Specter DIY",
            other => other.name(),
        }
    }

    /// The grey line under a brand's name in a list of `models`: its models
    /// there by their short names ("Nano Gen5, Flex, Stax"), nothing for a
    /// brand that is its one product.
    pub fn line(self, models: &[Model]) -> Option<String> {
        let own: Vec<Model> = models
            .iter()
            .copied()
            .filter(|model| model.brand() == self)
            .collect();
        match own.as_slice() {
            [] => None,
            [only] => (only.name() != self.title()).then(|| only.name().to_string()),
            many => Some(
                many.iter()
                    .map(|model| model.short())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
    }

    /// The brand's models a list offers.
    pub fn models(self) -> Vec<Model> {
        MODELS
            .into_iter()
            .filter(|model| model.brand() == self)
            .collect()
    }
}

impl Model {
    pub fn brand(self) -> Brand {
        match self {
            Model::LedgerGen5
            | Model::LedgerFlex
            | Model::LedgerStax
            | Model::LedgerNanoX
            | Model::LedgerNanoSPlus
            | Model::Ledger => Brand::Ledger,
            Model::BitBoxNova | Model::BitBox02 => Brand::BitBox,
            Model::Coldcard => Brand::Coldcard,
            Model::Jade => Brand::Jade,
            Model::Specter => Brand::Specter,
            Model::Krux => Brand::Krux,
        }
    }

    /// The product with its brand: "Ledger Flex".
    pub fn name(self) -> &'static str {
        match self {
            Model::LedgerGen5 => "Ledger Nano Gen5",
            Model::LedgerFlex => "Ledger Flex",
            Model::LedgerStax => "Ledger Stax",
            Model::LedgerNanoX => "Ledger Nano X",
            Model::LedgerNanoSPlus => "Ledger Nano S Plus",
            Model::Ledger => "Ledger",
            Model::BitBoxNova => "BitBox02 Nova",
            Model::BitBox02 => "BitBox02",
            Model::Coldcard => "Coldcard",
            Model::Jade => "Blockstream Jade",
            Model::Specter => "Specter DIY",
            Model::Krux => "Krux",
        }
    }

    /// The product under its brand's name: "Flex".
    pub fn short(self) -> &'static str {
        match self {
            Model::LedgerGen5 => "Nano Gen5",
            Model::LedgerFlex => "Flex",
            Model::LedgerStax => "Stax",
            Model::LedgerNanoX => "Nano X",
            Model::LedgerNanoSPlus => "Nano S Plus",
            other => other.name(),
        }
    }

    /// A device that is never plugged in: it shows and reads QR codes.
    pub fn by_qr(self) -> bool {
        self == Model::Krux
    }

    /// The name Talia's settings keep for the model, the iPhone app's ids
    /// where it has one.
    pub fn id(self) -> &'static str {
        match self {
            Model::LedgerGen5 => "gen5",
            Model::LedgerFlex => "flex",
            Model::LedgerStax => "stax",
            Model::LedgerNanoX => "nanoX",
            Model::LedgerNanoSPlus => "nanoSPlus",
            Model::Ledger => "ledger",
            Model::BitBoxNova => "nova",
            Model::BitBox02 => "bitbox02",
            Model::Coldcard => "coldcard",
            Model::Jade => "jade",
            Model::Specter => "specter",
            Model::Krux => "krux",
        }
    }

    pub fn from_id(id: &str) -> Option<Model> {
        MODELS
            .into_iter()
            .chain([Model::Ledger])
            .find(|model| model.id() == id)
    }

    pub fn drawing(self) -> Option<Drawing> {
        match self {
            Model::LedgerGen5 => Some(Drawing::Gen5),
            Model::LedgerFlex => Some(Drawing::Flex),
            Model::LedgerStax => Some(Drawing::Stax),
            Model::LedgerNanoX => Some(Drawing::NanoX),
            Model::LedgerNanoSPlus => Some(Drawing::NanoSPlus),
            Model::Ledger => Some(Drawing::Slab),
            Model::BitBoxNova => Some(Drawing::Nova),
            Model::BitBox02 | Model::Coldcard | Model::Jade | Model::Specter | Model::Krux => None,
        }
    }

    /// Whether the model is known for sure. A Ledger of unknown model is
    /// asked about once, among the Ledgers.
    pub fn is_exact(self) -> bool {
        self != Model::Ledger
    }

    /// The model a device's kind names, as the device library and a vault's
    /// settings spell it ("ledger", "bitbox02"): the brand's only model, or
    /// the brand's unknown one.
    pub fn of_kind(kind: &str) -> Option<Model> {
        match kind {
            "ledger" | "ledger-simulator" => Some(Model::Ledger),
            "bitbox02" => Some(Model::BitBox02),
            "coldcard" => Some(Model::Coldcard),
            "jade" => Some(Model::Jade),
            "specter" | "specter-simulator" => Some(Model::Specter),
            _ => None,
        }
    }

    /// The Ledger a USB product id names. The model is the id's high byte
    /// (0x40.. a Nano X) or, on old firmware, the id itself (0x0004).
    pub fn of_ledger_product(product_id: u16) -> Model {
        let model = if product_id > 0xFF {
            product_id >> 8
        } else {
            product_id
        };
        match model {
            0x40 | 0x04 => Model::LedgerNanoX,
            0x50 | 0x05 => Model::LedgerNanoSPlus,
            0x60 | 0x06 => Model::LedgerStax,
            0x70 | 0x07 => Model::LedgerFlex,
            0x80 | 0x08 => Model::LedgerGen5,
            _ => Model::Ledger,
        }
    }

    fn is_touch(self) -> bool {
        matches!(
            self,
            Model::LedgerGen5 | Model::LedgerFlex | Model::LedgerStax
        )
    }

    fn is_nano(self) -> bool {
        matches!(self, Model::LedgerNanoX | Model::LedgerNanoSPlus)
    }
}

/// What a window asks of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Job {
    /// Read a key. Nothing is approved on the device: the guide ends once it
    /// is started.
    Key,
    /// Show the vault to the device.
    Register,
    /// Sign a transaction.
    Sign,
    /// Show a receive address on the device's screen.
    Address,
}

/// What a step asks on the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ask {
    Pin,
    /// A Ledger's Bitcoin app.
    App,
    /// A BitBox: the side facing the client.
    Side,
    /// A BitBox: its password.
    Password,
    Job(Job),
}

/// The steps a model asks for a job, in order: what starts the device, then
/// the job (decided 2026-11-30, the iPhone app's plan: a Ledger's PIN and
/// Bitcoin app, a BitBox's side and password). Reading a key has no step of
/// its own.
pub fn plan(model: Model, job: Job) -> Vec<Ask> {
    let mut steps = match model.brand() {
        Brand::Ledger => vec![Ask::Pin, Ask::App],
        Brand::BitBox => vec![Ask::Side, Ask::Password],
        Brand::Coldcard | Brand::Jade | Brand::Specter => vec![Ask::Pin],
        // A Krux has its own steps, in the words of its own menus.
        Brand::Krux => return Vec::new(),
    };
    if job != Job::Key {
        steps.push(Ask::Job(job));
    }
    steps
}

/// How far a device is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Stage {
    /// Not seen yet: its first step.
    Start,
    /// Seen but locked: the last step before the job.
    Unlock,
    /// Started: the job, or nothing left for a job without a step.
    Job,
}

impl Stage {
    /// The step the stage is on, by its place in `plan`; the plan's length
    /// when every step is done.
    pub fn current(self, plan: &[Ask]) -> usize {
        let job = plan
            .iter()
            .position(|ask| matches!(ask, Ask::Job(_)))
            .unwrap_or(plan.len());
        match self {
            Stage::Start => 0,
            Stage::Unlock => job.saturating_sub(1),
            Stage::Job => job,
        }
    }
}

/// A Ledger's Bitcoin app, by network.
pub fn ledger_app(testnet: bool) -> &'static str {
    if testnet {
        "Bitcoin Test"
    } else {
        "Bitcoin"
    }
}

/// A step's words: its title, and the reason or gesture kept behind the
/// info dot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    pub title: String,
    pub info: Option<String>,
}

fn plug(model: Model) -> String {
    let device = model.brand().name();
    if model.brand() == Brand::BitBox {
        t!("devices-plug-bitbox", device = device)
    } else {
        t!("devices-plug", device = device)
    }
}

/// The words of one step on one model, the iPhone app's.
pub fn words(model: Model, ask: Ask, testnet: bool) -> Words {
    let device = model.brand().name();
    // Without the marks the translation library puts around a name: a line
    // holding them does not wrap where it should.
    let plain = |text: String| text.replace(['\u{2068}', '\u{2069}'], "");
    let words = |title: String, info: Option<String>| Words {
        title: plain(title),
        info: info.map(plain),
    };
    match ask {
        Ask::Pin => {
            let info = if model.is_touch() {
                format!("{} {}", plug(model), t!("devices-pin-info-touch"))
            } else {
                plug(model)
            };
            words(t!("devices-step-pin", device = device), Some(info))
        }
        Ask::App => words(t!("devices-step-app", app = ledger_app(testnet)), None),
        Ask::Side => words(t!("devices-step-side"), Some(plug(model))),
        Ask::Password => words(
            t!("devices-step-password"),
            Some(t!("devices-password-info", device = device)),
        ),
        Ask::Job(Job::Key) => words(String::new(), None),
        Ask::Job(Job::Register) => {
            let info = if model.brand() == Brand::BitBox {
                t!("devices-register-info-bitbox", device = device)
            } else if model.is_touch() {
                t!("devices-register-info-touch", device = device)
            } else if model.is_nano() {
                t!("devices-register-info-nano", device = device)
            } else {
                t!("devices-register-info", device = device)
            };
            words(t!("devices-job-register"), Some(info))
        }
        Ask::Job(Job::Address) => {
            let info = if model.brand() == Brand::BitBox {
                t!("devices-address-info-bitbox", device = device)
            } else if model.is_touch() {
                t!("devices-address-info-touch", device = device)
            } else if model.is_nano() {
                t!("devices-address-info-nano", device = device)
            } else {
                t!("devices-address-info", device = device)
            };
            words(t!("devices-job-address"), Some(info))
        }
        Ask::Job(Job::Sign) => {
            let info = if model.brand() == Brand::BitBox {
                t!("devices-sign-info-bitbox")
            } else if model.is_touch() {
                t!("devices-sign-info-touch")
            } else if model.is_nano() {
                t!("devices-sign-info-nano")
            } else {
                t!("devices-sign-info", device = device)
            };
            words(t!("devices-job-sign"), Some(info))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str) -> String {
        text.replace(['\u{2068}', '\u{2069}'], "")
    }

    #[test]
    fn every_listed_model_is_exact_and_named_once() {
        let mut names: Vec<&str> = MODELS.iter().map(|model| model.name()).collect();
        assert!(MODELS.iter().all(|model| model.is_exact()));
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), MODELS.len());
    }

    #[test]
    fn a_brand_lists_its_own_models() {
        assert_eq!(Brand::Ledger.models().len(), 5);
        assert_eq!(
            Brand::Ledger.line(&MODELS).as_deref(),
            Some("Nano Gen5, Flex, Stax, Nano X, Nano S Plus")
        );
        assert_eq!(
            Brand::BitBox.line(&MODELS).as_deref(),
            Some("BitBox02 Nova, BitBox02")
        );
        // A brand that is its one product has no second line.
        assert_eq!(Brand::Krux.line(&MODELS), None);
        assert_eq!(Brand::Coldcard.line(&MODELS), None);
        for model in MODELS.into_iter().chain([Model::Ledger]) {
            assert_eq!(Model::from_id(model.id()), Some(model));
        }
        assert!(BRANDS.iter().all(|brand| !brand.models().is_empty()));
        assert_eq!(Brand::BitBox.models(), [Model::BitBoxNova, Model::BitBox02]);
        assert_eq!(Brand::Jade.models(), [Model::Jade]);
    }

    #[test]
    fn a_ledger_is_told_by_its_usb_product() {
        assert_eq!(Model::of_ledger_product(0x4011), Model::LedgerNanoX);
        assert_eq!(Model::of_ledger_product(0x5015), Model::LedgerNanoSPlus);
        assert_eq!(Model::of_ledger_product(0x6011), Model::LedgerStax);
        assert_eq!(Model::of_ledger_product(0x7011), Model::LedgerFlex);
        assert_eq!(Model::of_ledger_product(0x8011), Model::LedgerGen5);
        assert_eq!(Model::of_ledger_product(0x0004), Model::LedgerNanoX);
        // A model this version does not list is still a Ledger.
        assert_eq!(Model::of_ledger_product(0x1011), Model::Ledger);
        assert_eq!(Model::of_ledger_product(0x9011), Model::Ledger);
    }

    #[test]
    fn a_kind_names_the_brands_model() {
        assert_eq!(Model::of_kind("ledger"), Some(Model::Ledger));
        assert_eq!(Model::of_kind("bitbox02"), Some(Model::BitBox02));
        assert_eq!(Model::of_kind("jade"), Some(Model::Jade));
        assert_eq!(Model::of_kind("passport"), None);
    }

    #[test]
    fn the_plan_is_the_start_then_the_job() {
        assert_eq!(
            plan(Model::LedgerFlex, Job::Sign),
            [Ask::Pin, Ask::App, Ask::Job(Job::Sign)]
        );
        assert_eq!(
            plan(Model::BitBoxNova, Job::Address),
            [Ask::Side, Ask::Password, Ask::Job(Job::Address)]
        );
        assert_eq!(
            plan(Model::Coldcard, Job::Register),
            [Ask::Pin, Ask::Job(Job::Register)]
        );
        // Reading a key asks nothing on the device once it is started.
        assert_eq!(plan(Model::LedgerNanoX, Job::Key), [Ask::Pin, Ask::App]);
    }

    #[test]
    fn a_stage_names_its_step() {
        let sign = plan(Model::BitBoxNova, Job::Sign);
        assert_eq!(Stage::Start.current(&sign), 0);
        assert_eq!(Stage::Unlock.current(&sign), 1);
        assert_eq!(Stage::Job.current(&sign), 2);
        let key = plan(Model::Jade, Job::Key);
        assert_eq!(Stage::Unlock.current(&key), 0);
        // Every step done.
        assert_eq!(Stage::Job.current(&key), key.len());
    }

    #[test]
    fn the_steps_speak_the_phones_words() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        let pin = words(Model::LedgerFlex, Ask::Pin, false);
        assert_eq!(plain(&pin.title), "Enter your PIN on the Ledger");
        assert_eq!(
            plain(&pin.info.unwrap()),
            "Plug the Ledger in first. Press the side button if it is off. The keys change places each time."
        );
        assert_eq!(
            plain(&words(Model::LedgerNanoX, Ask::App, true).title),
            "Open the Bitcoin Test app"
        );
        assert_eq!(
            plain(&words(Model::BitBoxNova, Ask::Side, false).title),
            "Tap the side facing you"
        );
        let sign = words(Model::Jade, Ask::Job(Job::Sign), false);
        assert_eq!(sign.title, "Sign the transaction");
        assert_eq!(
            plain(&sign.info.unwrap()),
            "Move through the pages on the Jade. Approve on the last page."
        );
    }

    #[test]
    fn no_step_says_hardware_wallet_or_uses_a_long_dash() {
        liana_i18n::set_locale(liana_i18n::SupportedLocale::En);
        for model in MODELS.into_iter().chain([Model::Ledger]) {
            for job in [Job::Key, Job::Register, Job::Sign, Job::Address] {
                for ask in plan(model, job) {
                    let words = words(model, ask, false);
                    let all = format!("{} {}", words.title, words.info.unwrap_or_default());
                    assert!(!all.contains('\u{2014}'), "{all}");
                    assert!(!all.to_lowercase().contains("hardware wallet"), "{all}");
                }
            }
        }
    }
}
