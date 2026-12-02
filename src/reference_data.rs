//! Load an exact local edition of an optional local reference input.

use crate::packs::sha256_hex;
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

const LIMIT: u64 = 16 * 1024 * 1024;

pub(crate) struct Asset {
    file: &'static str,
    expected: &'static str,
}

impl Asset {
    pub(crate) fn read(&self) -> Result<Vec<u8>, String> {
        let directory = match std::env::var_os("PALIKOI_REFERENCE_DATA")
            .or_else(|| std::env::var_os("MANTLUME_REFERENCE_DATA"))
        {
            Some(path) if path.is_empty() => None,
            Some(path) => Some(PathBuf::from(path)),
            None => crate::packs::configuration_directory(false)
                .map(|directory| directory.join("Reference Data")),
        };
        let directory = directory.ok_or_else(|| self.location_hint())?;
        let file = directory.join(self.file);
        let mut data = Vec::new();
        File::open(&file)
            .and_then(|handle| handle.take(LIMIT + 1).read_to_end(&mut data))
            .map_err(|error| {
                format!(
                    "Read reference input {}: {error}. {}",
                    file.display(),
                    self.location_hint()
                )
            })?;
        if data.len() as u64 > LIMIT || sha256_hex(&data) != self.expected {
            return Err(format!(
                "Reference input {} differs from the expected SHA-256 {}.",
                file.display(),
                self.expected
            ));
        }
        Ok(data)
    }

    fn location_hint(&self) -> String {
        format!(
            "Place the matching {} file in the Palikoi Reference Data folder or set PALIKOI_REFERENCE_DATA.",
            self.file
        )
    }

    pub(crate) fn text(&self) -> Result<String, String> {
        String::from_utf8(self.read()?)
            .map_err(|error| format!("Reference input {} is not UTF-8: {error}", self.file))
    }
}

pub(crate) const METAPELITE: Asset = Asset {
    file: "metapelite-thermo-v1.json",
    expected: "271122434055ef97033feb0649b0a2700bd2f9dfc28dd3e55615d58068c5fd27",
};
pub(crate) const GLEN_ROY_MANIFEST: Asset = Asset {
    file: "glen-roy-whole-rock.json",
    expected: "2f4975f99d0cab5c10210fea6088b1652b61ecf7aaafaab0552274583b3efebf",
};
pub(crate) const GLEN_ROY_TABLE: Asset = Asset {
    file: "glen-roy-whole-rock.mtp",
    expected: "9ab2d33108b2eba97fb7ba3fa3d60b8e717e4b9b570ade3f2e188bc352906f88",
};
pub(crate) const ACEBUCHES_MANIFEST: Asset = Asset {
    file: "acebuches-metabasite.json",
    expected: "7e6c67725ad44dfe6cab0826d04544cf274fc0456fc9480c34cecbea64ee82b5",
};
pub(crate) const ACEBUCHES_TABLE: Asset = Asset {
    file: "acebuches-metabasite.mtp",
    expected: "e6d17e92275c44a9539ac858d72f0ac9059aa945015180d5305d5924576077dd",
};
pub(crate) const CAPSULE_MANIFEST: Asset = Asset {
    file: "16lzwx2-metabasite.json",
    expected: "0f17c7908be7a010140ef6627f2158c988a9b84eec734b589a716e0068c4fefb",
};
pub(crate) const CAPSULE_TABLE: Asset = Asset {
    file: "16lzwx2-metabasite.mtp",
    expected: "b36f0e905211ebd8cca3e92d4bf9a6d2a3ff1e98a9abdb2d2bf1e1b341c18531",
};
pub(crate) const CAPSULE_OBSERVATIONS: Asset = Asset {
    file: "16lzwx2-wang.json",
    expected: "9cfc8f325531f5ec291442f1d159cd69316c99814df37253b880c1f7f1e6f662",
};
pub(crate) const KESKIN: Asset = Asset {
    file: "keskin-erzurum-kars-1994.json",
    expected: "12331d9051341f08c7e9b33fd7977773cc2a52685f45b4f9c5f23087ea552a8b",
};

#[cfg(target_os = "macos")]
pub(crate) const MERCURY_IMAGE: Asset = Asset {
    file: "mercury.jpg",
    expected: "fad24fd209c6996c1e09910400d47e7a589c090c26f06564e6e9121f0183a155",
};

#[cfg(target_os = "macos")]
pub(crate) const CERES_IMAGE: Asset = Asset {
    file: "ceres.jpg",
    expected: "03a41d782c7af2792152efa56b13365a3e3b2640d2b7e9db432c5784abcbd84d",
};

#[cfg(target_os = "macos")]
pub(crate) const VESTA_IMAGE: Asset = Asset {
    file: "vesta.jpg",
    expected: "13031bfed7aebb9602275d61d1650dc0b99cc60f9431a00d2dd03610c095ec6d",
};
