//! The temperature of the processor. Registers from `Amd17Cpu.cs` and `IntelCpu.cs` of
//! LibreHardwareMonitor (MPL-2.0), see `docs/protocols/fans.md`.

use crate::control::{Bank, SensorInfo};

/// Processors slow themselves down shortly after this.
const LIMIT: u8 = 90;

/// How to ask for a register. `None` when it does not answer.
pub trait Registers {
    fn read(&mut self, register: u32) -> Option<u64>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Maker {
    /// Zen and newer.
    Amd,
    Intel,
}

pub struct Processor<R> {
    pub registers: R,
    pub maker: Maker,
    /// The full name of the model.
    pub name: String,
}

const AMD_TEMPERATURE: u32 = 0x0005_9800;
const INTEL_PACKAGE: u32 = 0x1B1;
const INTEL_TARGET: u32 = 0x1A2;

fn amd(raw: u64, name: &str) -> f32 {
    let shifted = raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000;
    let celsius = (raw >> 21 & 0x7FF) as f32 * 0.125 - if shifted { 49. } else { 0. };
    // The first models report more than they have, to make their fans faster.
    let extra = match () {
        () if ["1600X", "1700X", "1800X"].iter().any(|m| name.contains(m)) => 20.,
        () if ["Threadripper 19", "Threadripper 29"].iter().any(|m| name.contains(m)) => 27.,
        () if name.contains("2700X") => 10.,
        () => 0.,
    };
    celsius - extra
}

/// Counts down from the highest temperature that the processor allows.
fn intel(package: u64, target: u64) -> Option<f32> {
    let valid = package & 0x8000_0000 != 0;
    let highest = target >> 16 & 0xFF;
    (valid && highest > 0).then_some(highest as f32 - (package >> 16 & 0x7F) as f32)
}

impl<R: Registers> Bank for Processor<R> {
    fn sensors(&self) -> Vec<SensorInfo> {
        vec![SensorInfo { id: crate::CPU.into(), name: "Processor".into(), limit: Some(LIMIT) }]
    }

    fn celsius(&mut self, _: usize) -> Option<f32> {
        let celsius = match self.maker {
            Maker::Amd => amd(self.registers.read(AMD_TEMPERATURE)?, &self.name),
            Maker::Intel => {
                intel(self.registers.read(INTEL_PACKAGE)?, self.registers.read(INTEL_TARGET)?)?
            }
        };
        (1. ..=125.).contains(&celsius).then_some(celsius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answers(Vec<(u32, u64)>);

    impl Registers for Answers {
        fn read(&mut self, register: u32) -> Option<u64> {
            self.0.iter().find(|(r, _)| *r == register).map(|(_, value)| *value)
        }
    }

    fn celsius(maker: Maker, name: &str, answers: &[(u32, u64)]) -> Option<f32> {
        let registers = Answers(answers.into());
        Processor { registers, maker, name: name.into() }.celsius(0)
    }

    #[test]
    fn decodes_amd() {
        let at = |raw| celsius(Maker::Amd, "AMD Ryzen 5 5600X", &[(AMD_TEMPERATURE, raw)]);
        assert_eq!(at(400 << 21), Some(50.));
        assert_eq!(at((49 * 8 + 452) << 21 | 0x8_0000), Some(56.5));
        assert_eq!(at((49 * 8 + 452) << 21 | 0x3_0000), Some(56.5));
        assert_eq!(at(0), None);
        assert_eq!(at(0xFFFF_FFFF), None, "nobody answered");
        assert_eq!(celsius(Maker::Amd, "", &[]), None);
        let old = celsius(Maker::Amd, "AMD Ryzen 7 2700X", &[(AMD_TEMPERATURE, 480 << 21)]);
        assert_eq!(old, Some(50.));
    }

    #[test]
    fn decodes_intel() {
        let at = |package| {
            celsius(Maker::Intel, "", &[(INTEL_PACKAGE, package), (INTEL_TARGET, 100 << 16)])
        };
        assert_eq!(at(0x8000_0000 | 58 << 16), Some(42.));
        assert_eq!(at(58 << 16), None, "not valid");
    }
}
