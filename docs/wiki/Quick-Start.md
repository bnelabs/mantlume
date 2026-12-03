# Quick start

Open Palikoi to see Earth. The other bodies appear in the body selector, and each body has its own applicable map layers.

1. Drag the globe and scroll or use the zoom controls. A click reads the coordinates and bundled map class at that position. Use **Find a place** for a catalogued name, or **Go to coordinates** for an arbitrary latitude and east longitude.
2. Enable the layers needed for your question. On Earth, **Plate motion tracks** animates two GPlates reference points from 0 to 120 Ma. Install the optional EarthByte pack to explore resolved topology from 0 to 410 Ma with the **Plate reconstruction** layer. **Geologic units** opens mapped units on the Moon and Mars. [EarthByte pack](Plate-Reconstruction.md)
3. Open **Simulation** and select **Edit inputs** to enter a carbonate-water scenario. Play the trajectory or use the slider. Positive net dissolution adds dissolved calcium and inorganic carbon. Negative values represent precipitation.
4. Open **Crystals** to orbit the calcite unit cell or see the carbonate group's geometry. A labeled sketch clarifies atomic identities and coordination.

Use **1**, **2**, **3** and **4** to switch workspaces. **F** opens place search, **0** resets the view, and **Space** starts or pauses the current timeline.

Press **⌘K** on macOS to search commands, bodies and catalogued sites. Type a command and press **Return** to open the top match.

In the local candidate, **Study** or **S** opens the map-led workspace. Import a saved coupled project to review the bound assay, regional observations and modeled section. [Study workspace](Study-Workspace.md)

Use `palikoi project export-viewer INPUT.json NEW.html` to open a saved study in a browser offline. The file carries the archived evidence, plot controls and a digest check. [Viewer exports](Exports.md#offline-browser-viewer)

To add publisher geology, import an extracted atlas-pack folder or its manifest. **Data sources** offers curated packs, direct queries of selected public records, reviewed literature, and dated sample table imports. Use **Manage layers** to choose which installed datasets appear and click the map for exact source records. **Explore planetary imagery** opens close views on the Moon, Mars, Venus, Mercury, Ceres, Vesta and Io. [Pack downloads and loading](Atlas-Packs.md) · [Dates and public databases](Literature-Sources.md)

Use **Simulation → Compare scenarios** or press **C** in the Simulation workspace. Edit and run several cases, carry your current calcite water measurements into the comparison, or choose a built-in example. The same requests work in the CLI and through a connected MCP harness. [Scenario experiments](Scenario-Experiments.md)

Open **Simulation → Amphibolite benchmark** to compare measured and modeled capsule melt with the reported experimental uncertainty. [Experimental conditions and error report](Metabasite.md#independent-16lzwx2-garnet-amphibolite-benchmark)

Choose **Metamorphic pressure–temperature path** and run the Glen Roy example. Read the numbered path on the diagram and compare the stable phases at each waypoint. **Show site in Atlas** centers the globe on the field locality and attaches the run inputs to that point for the session. [Glen Roy inputs and interpretation](Scenario-Experiments.md#formation-bound-metamorphic-path)

Open **Simulation → Whole-rock equilibrium** or press **G** in Simulation. The editor starts with the measured Glen Roy mean. Choose **Import assay CSV** for another sample, set the retained H₂O and ferric Fe fraction, and edit the pressure–temperature knots. **Calculate assemblages** gives phase amounts and oxide balances at every sampled point. From the result, open **Phase diagram** to inspect phase fields, path overlay, and water and iron sweeps. [Whole-rock input guide](Scenario-Experiments.md#calculate-equilibrium-for-your-own-whole-rock-assay)

## Bring your own data

Choose **Preview a dataset or mapping recipe** from the command palette, or drop a CSV, TSV, GeoJSON, LAS or CIF file on the app. Review the detected fields, units, source row numbers, below-detection values and geographic coordinates. Edit a table mapping in the inspector and choose **Refresh preview** before saving the offline pack. **Map preview** plots the valid source locations. A CIF preview displays the symmetry-expanded unit cell and saves a crystallographic source archive.

Use **Import** with a UTF-8 CSV. A named point requires `name`, `latitude` and `longitude`. The optional `source` records the laboratory, field notebook or persistent identifier. For calcite calculations include `ph`, `calcium_molkg` and `carbon_molkg` together. Calcium and carbon mean total dissolved calcium and total dissolved inorganic carbon in mol/kg water. Leave all three empty for a location-only row.

```csv
name,latitude,longitude,source,ph,calcium_molkg,carbon_molkg
Example spring,38.15,15.02,Synthetic tutorial water,7.65,0.00045,0.00120
```

Open the selected terrestrial sample in Simulation, then review ionic strength, starting calcite, reactive surface area and the kinetic coefficient. These currently start with the reference-case values. Log the analysis date, uncertainty and mass-to-molality conversions in your source records.

Image import accepts a single PNG, JPEG or TIFF for each body in the session, up to 25 million pixels. The layout must be 2:1, north-up, with edge coordinates of −180° and +180° longitude, +90° at the top and east to the right. Supply an image already projected to that layout. Image colors provide visual context. Keep quantitative grids and original GIS files independently.

Sample and image imports stay in the current session. The app remembers the paths of installed atlas packs. Keep the original samples and images, and export the computed scenario as JSON for replay. [Output formats](Exports.md)
