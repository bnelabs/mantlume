# Data terms for research releases

Palikoi-authored software and documentation are licensed under Apache 2.0. Third-party data, imagery, calibration material and dependencies retain their respective terms. The release data manifest identifies bundled source files by SHA-256 and records publisher, citation and reuse terms for those files and the principal optional research packs. Each extracted atlas pack carries its own edition, citation and layer metadata. [Software license](../../LICENSE) · [Notices](../../NOTICE) · [Release manifest](../release-data-sources.json) · [Atlas pack format](Atlas-Packs.md)

The companion Palikoi data repository inventories the optional pack editions, archive and layer hashes, and publisher access details. Use the app's source manifest for the exact files bundled in each software version. Optional packs can be installed from a versioned archive or built locally from the publisher's data under the cited terms. Keep the original version and digests available for saved project replay.

| Material | Verified licence or reuse basis |
| --- | --- |
| ICS 2026/06 | The pinned chart RDF declares CC BY 4.0. Palikoi credits the International Commission on Stratigraphy and converts the source hierarchy, ages, precision notes and colors to the atlas timeline. [Pinned data and terms](https://github.com/i-c-stratigraphy/chart/tree/6c565a046be6b2e8e9a9a7c59251e8c4991bd1af) |
| IODP Expedition 313 | The six archived PANGAEA TSVs declare CC BY 3.0. Their DOI-specific attribution and the section's projection, derived run bottoms and treatment of qualified depths appear in the source inventory. [Borehole sources and transformations](Atlas-Packs.md#subsurface-sections) |
| Ranked researcher and dataset metadata | The dated OpenAlex screen and DataCite relationship metadata carry their open metadata grants. Dataset files have their own rights statements and scientific suitability review. [Inventory methods](Literature-Sources.md#researcher-and-dataset-inventory) |
| Zircon chronology and Toluca specimens | The versioned Wu archive declares CC BY 4.0, with original paper citations carried on the dated rows. PANGAEA Toluca EA1 declares CC BY 3.0. The original table is bundled unchanged with citation. [Zircon archive](https://doi.org/10.5281/zenodo.8303076) · [Toluca table](https://doi.pangaea.de/10.1594/PANGAEA.857521) |
| EarthByte 3.0 | The versioned EarthByte pack follows the publisher's CC BY 4.0 grant with attribution, input hashes and a record of the preparation transformations. [Dataset and licence](https://doi.org/10.5281/zenodo.14188878) |
| Wang 16LZWX2 observations | The authors' deposited Tables 1–4 are CC BY 4.0. Palikoi includes the selected, checked numeric transcription with the original citations and table hashes. [Licensed data v1](https://doi.org/10.6084/m9.figshare.10381931.v1) · [Reference fixture](../../tests/fixtures/16lzwx2-wang.json) |
| Neutral-atom XRD form factors | The bundled table retains 98 neutral-atom rows from the Waasmaier–Kirfel DABAX file. The manifest pins both the original and extracted bytes. Keep the pinned archive's MIT notice and cite the authors. [Paper](https://journals.iucr.org/paper?cnor=sh0059) · [DABAX licence](https://github.com/oasys-kit/DabaxFiles/blob/82de24d6347fea370671e2deace7ae310f940b00/LICENSE) |
| Ontario Grenville | GSC Open File 9169 authorizes its specified non-commercial reproduction and requires written NRCan permission for commercial reproduction or distribution. Preserve the Crown attribution and source credit on this optional pack and cite the separately sourced Whetstone observations. [Publisher terms](https://publications.gc.ca/collections/collection_2024/rncan-nrcan/m183-2/M183-2-9169-eng.pdf#page=2) |
| Great Britain and West Buchan | BGS Geology 625K is provided under the Open Government Licence and requires BGS attribution. The specimen pack draws on the separately licensed Pattison and Goldsmith supplement. [BGS terms](https://www.bgs.ac.uk/datasets/bgs-geology-625k/) · [Specimen data](https://doi.org/10.6084/m9.figshare.16515396.v1) |
| IHFC heat-flow control | GFZ v2026.03 declares CC BY 4.0. The local study pack preserves three row identities, original cell addresses and strings, workbook digest, attribution, and conversion from published mW/m² to W/m² in evidence reports. [GFZ data description and terms](https://datapub.gfz-potsdam.de/download/10.5880.FIDGEO.2024.014-VEueRf/GHFDB-R2024_v.2026.03_data_description.pdf#page=2) |
| Planetary imagery | Carry the product-level NASA, USGS and partner credits. The Dawn FC derivatives need a product-level reuse determination. [NASA terms](https://www.nasa.gov/nasa-brand-center/images-and-media/) · [Dawn imagery and credits](Data.md#planetary-site-imagery) |
| Thermodynamic reference data and capsule measurements | Identify the generated grids, source-derived phase coefficients and cited numerical transcriptions individually. The GPL-3.0 license identifies the terms of the MAGEMin preparation engine and specifies how it applies to program output. The release review also covers the original calibration and observation sources. [Pinned MAGEMin licence](https://raw.githubusercontent.com/ComputationalThermodynamics/MAGEMin/129845602aa559731b6b0146e4581bd0e75a2642/LICENSE) · [Thermodynamic methods](Methods.md) · [16LZWX2 study](https://doi.org/10.1029/2019JB018392) |

The Lake Van recipe prepares the numerical observations locally and retains the corrected paper's DOI on the records. The public database catalog links to publisher-controlled downloads with independent product terms. [North Lake Van](Atlas-Packs.md#north-lake-van-dated-specimens) · [Literature and archive imports](Literature-Sources.md)

For imported publisher layers, preserve the named product, query or DOI version, original bytes and digest, record identity and source-specific attribution. Public release of a derived pack requires checking its exact source terms and transformations. Keep the GEOROC publication's share-alike terms on derived material when they apply, and the BGS credit on BRITROCKS imagery and separately licensed BGS data. [Earth publisher terms and citations](Literature-Sources.md#earth-survey-fossil-and-engineering-presets) · [GEOROC source files](https://doi.org/10.25625/RZZ9VM) · [BGS imagery attribution](https://www.bgs.ac.uk/information-hub/photos-and-images/)

The candidate review records Cargo platform resolution and source notice hashes for the optional companion. Check the dependency and embedded-asset notices against the exact candidate before redistribution.

## Set up local reference data

Use the file names and SHA-256 digests from the release manifest for your Palikoi version. Place the licensed files in the same directory. The setup tool accepts either a flat directory of reference files or the original relative paths shown in the manifest. [Files, sources and digests](../release-data-sources.json)

| Operating system | Default Reference Data directory |
| --- | --- |
| macOS | `~/Library/Application Support/Palikoi/Reference Data` |
| Windows | `%LOCALAPPDATA%\Palikoi\Reference Data` |
| Linux | `${XDG_CONFIG_HOME:-~/.config}/palikoi/Reference Data` |

From a checkout or source archive for the same version, verify and install the exact files with Python 3. Set `PALIKOI_REFERENCE_DATA` to use a different directory, or give the setup tool `--destination DIR` and point Palikoi at that directory.

```sh
python3 -B tools/setup_reference_data.py install /path/to/licensed-inputs
python3 -B tools/setup_reference_data.py check
```

Use `--group GROUP_ID` on either command to select the files for a specific source group. Repeat it to select several groups. The installer verifies the entire selected set before copying any files. Restart the desktop app or MCP server after installation. The missing-file and hash-mismatch messages link back to these steps.

To run the thermodynamic and Keskin regression tests against a verified installation, point Cargo at the same reference directory. The publisher network check has its own test.

```sh
CARGO_TARGET_DIR="$(mktemp -d "${TMPDIR:-/tmp}/palikoi-reference.XXXXXX")" \
  PALIKOI_REFERENCE_DATA=/path/to/verified-reference-data \
  cargo test --locked --offline --lib -- --ignored --skip native_session_loads_publisher_json --skip holland_hornblende_correction_has_its_own_replay
```

After preparing both optional Holland calibrations, run the hornblende control with `cargo test --locked --offline --lib holland_hornblende_correction_has_its_own_replay -- --ignored` using the same temporary Cargo target directory and reference data override.

### Rebuild a pinned numerical input

For the generated calibrations, the setup tool runs the preparation scripts in a temporary directory and installs each output only when its SHA-256 matches the release manifest. Use the source and sampler from the same version of the repository. The preparation environment is separate from the Palikoi runtime.

```sh
python3 -B tools/setup_reference_data.py build acebuches --sampler /path/to/sample-metabasite
python3 -B tools/setup_reference_data.py build 16lzwx2 --sampler /path/to/sample-metabasite
python3 -B tools/setup_reference_data.py build metapelite --sampler /path/to/sample-metapelite
python3 -B tools/setup_reference_data.py build metabasite-live --sampler /path/to/green-calibration-sampler
python3 -B tools/setup_reference_data.py build igneous-live --sampler /path/to/holland-calibration-sampler
python3 -B tools/setup_reference_data.py build igneous-hb-corrected-live --sampler /path/to/holland-calibration-sampler
python3 -B tools/setup_reference_data.py build glen-roy
```

Compile the Green sampler against MAGEMin 2.1.0 and the Holland sampler against MAGEMin v1.3.4 with `PALIKOI_MAGEMIN_HOLLAND_2018` defined. Both use the repository's `tools/sample_metapelite_thermodynamics.c`. These libraries are preparation inputs. The corrected Holland recipe derives its Ti-tschermakite activity from the v1.4.9 term and writes a separately pinned local file. The installed workbench uses the verified coefficient files offline. [Version and digest inventory](../release-data-sources.json) · [Hornblende check](Igneous-Petrology.md#hornblende-activity-correction)

The 16LZWX2 recipe verifies the bundled observation fixture before using it. For metapelite, use NumPy 2.4.6 and SciPy 1.17.1 in a preparation Python environment. For Glen Roy, set `MAGEMIN_LIB_PATH` for the `magemin` 0.1.3 Python wrapper and supply the pinned manifest in the reference directory or with `--glen-roy-manifest FILE`. [Metapelite and Glen Roy preparation](Methods.md) · [Metabasite sampling](Metabasite.md)

For Apple Silicon, compile the C samplers from this repository against MAGEMin 2.1.0 revision `129845602aa559731b6b0146e4581bd0e75a2642` and NLopt 2.8.0. The official JuliaBinaryWrappers archives used for reproduction have SHA-256 `44758b113038f29345b980d16d125500db6327b1732618d9638c033d2619fadb` (MAGEMin) and `9d3bcd81ca220a8761a21074d8073012720394f20b26499da1b5718af59c6976` (NLopt). Extract them separately and point each variable at the extracted directory. [MAGEMin source](https://github.com/ComputationalThermodynamics/MAGEMin/tree/129845602aa559731b6b0146e4581bd0e75a2642) · [MAGEMin binaries](https://github.com/JuliaBinaryWrappers/MAGEMin_jll.jl/releases/tag/MAGEMin-v2.1.0%2B0) · [NLopt binaries](https://github.com/JuliaBinaryWrappers/NLopt_jll.jl/releases/tag/NLopt-v2.8.0%2B0)

```sh
cc -O2 -I "$magemin_source/src" -I "$nlopt_binary/include" \
  -L "$magemin_binary/lib" -Wl,-rpath,"$magemin_binary/lib" \
  -Wl,-rpath,"$nlopt_binary/lib" tools/sample_metabasite_equilibria.c \
  -lMAGEMin -o /path/to/sample-metabasite
```

For the metapelite extractor, compile `tools/sample_metapelite_thermodynamics.c` with the same inputs and use `/path/to/sample-metapelite` as the output path. The exact generated artifacts remain tied to their source manifests and checksums. Keep investigation runs that differ from the published checksums under a separate model or pack edition.

### Redistribution review

| Source group | Evidence to record before bundling |
| --- | --- |
| MESSENGER MDIS and Dawn FC | Confirm the exact Trek product, source credit and reuse terms for each stitched mosaic. NASA's policy calls for checking separately credited material. [NASA media policy](https://www.nasa.gov/nasa-brand-center/images-and-media/) · [Product inventory](Data.md#in-the-offline-app) |
| Equilibrium reference grids and metapelite calibration | Match each bulk assay, activity–composition model, fitted coefficient and generated file to its source terms. The pinned software license addresses program output separately. [MAGEMin license](https://raw.githubusercontent.com/ComputationalThermodynamics/MAGEMin/129845602aa559731b6b0146e4581bd0e75a2642/LICENSE) · [Methods](Methods.md) |
| Keskin 1994 | The thesis identifies the author as copyright holder and requests prior written consent for publishing its data or quotations. Record the reuse basis for the transcribed numeric observations and specimen labels. [Durham repository copy](https://etheses.durham.ac.uk/id/eprint/5883/1/5883_3298.PDF#page=5) |
