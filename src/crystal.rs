use crate::geometry::Vec3;

pub const SOURCE: &str = "COD 9009668 · Sitepu, O’Connor & Li (2005)";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Ca,
    C,
    O,
}

impl Element {
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Ca => "Ca",
            Self::C => "C",
            Self::O => "O",
        }
    }

    pub fn render_color(self) -> [u8; 3] {
        match self {
            Self::Ca => [127, 192, 210],
            Self::C => [197, 203, 214],
            Self::O => [226, 133, 105],
        }
    }

    pub fn render_radius(self) -> f64 {
        match self {
            Self::Ca => 0.48,
            Self::C => 0.30,
            Self::O => 0.34,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Atom {
    pub element: Element,
    pub fractional: Vec3,
    pub position: Vec3,
}

#[derive(Clone, Debug)]
pub struct Crystal {
    pub atoms: Vec<Atom>,
    pub axes: [Vec3; 3],
    pub bonds: Vec<(usize, usize)>,
}

impl Crystal {
    pub fn calcite() -> Self {
        let cif = include_str!("../assets/calcite.cif");
        let field = |label: &str| {
            cif.lines()
                .find_map(|line| line.strip_prefix(label))
                .unwrap()
                .trim()
                .parse::<f64>()
                .unwrap()
        };
        let a = field("_cell_length_a");
        let b = field("_cell_length_b");
        let c = field("_cell_length_c");
        let alpha = field("_cell_angle_alpha").to_radians();
        let beta = field("_cell_angle_beta").to_radians();
        let gamma = field("_cell_angle_gamma").to_radians();
        let c_y = (alpha.cos() - beta.cos() * gamma.cos()) / gamma.sin();
        let axes = [
            Vec3(a, 0.0, 0.0),
            Vec3(b * gamma.cos(), b * gamma.sin(), 0.0),
            Vec3(
                c * beta.cos(),
                c * c_y,
                c * (1.0 - beta.cos().powi(2) - c_y.powi(2)).sqrt(),
            ),
        ];

        let to_cartesian = |v: Vec3| axes[0] * v.0 + axes[1] * v.1 + axes[2] * v.2;
        let operations = cif
            .split_once("_symmetry_equiv_pos_as_xyz\n")
            .unwrap()
            .1
            .lines()
            .take_while(|line| !line.trim().is_empty() && !line.starts_with("loop_"))
            .collect::<Vec<_>>();
        let mut atoms = Vec::<Atom>::new();
        for line in cif
            .split_once("_atom_site_U_iso_or_equiv\n")
            .unwrap()
            .1
            .lines()
        {
            let mut fields = line.split_whitespace();
            let element = match fields.next() {
                Some("Ca") => Element::Ca,
                Some("C") => Element::C,
                Some("O") => Element::O,
                _ => continue,
            };
            let coords =
                std::array::from_fn::<_, 3, _>(|_| fields.next().unwrap().parse().unwrap());
            for operation in &operations {
                let mut components = operation.split(',');
                let result = std::array::from_fn::<_, 3, _>(|_| {
                    let value =
                        symmetry_coordinate(components.next().unwrap(), coords).rem_euclid(1.0);
                    if (1.0 - value).abs() < 1e-9 {
                        0.0
                    } else {
                        value
                    }
                });
                let fraction = Vec3(result[0], result[1], result[2]);
                if !atoms.iter().any(|atom| {
                    atom.element == element && (atom.fractional - fraction).norm() < 1e-8
                }) {
                    atoms.push(Atom {
                        element,
                        fractional: fraction,
                        position: to_cartesian(fraction),
                    });
                }
            }
        }
        let mut bonds = Vec::new();
        for i in 0..atoms.len() {
            for j in i + 1..atoms.len() {
                let length = (atoms[j].position - atoms[i].position).norm();
                let limit = match (atoms[i].element, atoms[j].element) {
                    (Element::C, Element::O) | (Element::O, Element::C) => 1.52,
                    (Element::Ca, Element::O) | (Element::O, Element::Ca) => 2.75,
                    _ => 0.0,
                };
                if length <= limit {
                    bonds.push((i, j));
                }
            }
        }
        Self { atoms, axes, bonds }
    }

    pub fn carbonate(&self) -> Self {
        let center = self.atoms.iter().find(|a| a.element == Element::C).unwrap();
        let mut atoms = vec![Atom {
            position: Vec3::default(),
            ..*center
        }];
        for site in self.atoms.iter().filter(|site| site.element == Element::O) {
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        let relative = site.position
                            + self.axes[0] * f64::from(x)
                            + self.axes[1] * f64::from(y)
                            + self.axes[2] * f64::from(z)
                            - center.position;
                        if relative.norm() < 1.52 {
                            atoms.push(Atom {
                                position: relative,
                                ..*site
                            });
                        }
                    }
                }
            }
        }
        let bonds = (1..atoms.len()).map(|index| (0, index)).collect();
        Self {
            atoms,
            axes: [Vec3::default(); 3],
            bonds,
        }
    }

    pub fn center(&self) -> Vec3 {
        (self.axes[0] + self.axes[1] + self.axes[2]) * 0.5
    }
}

fn symmetry_coordinate(expression: &str, coords: [f64; 3]) -> f64 {
    expression
        .trim()
        .replace('-', "+-")
        .split('+')
        .filter(|term| !term.is_empty())
        .map(|term| {
            let (sign, term) = term
                .strip_prefix('-')
                .map_or((1.0, term), |rest| (-1.0, rest));
            let value = match term {
                "x" => coords[0],
                "y" => coords[1],
                "z" => coords[2],
                _ => {
                    if let Some((first, second)) = term.split_once('/') {
                        first.parse::<f64>().unwrap() / second.parse::<f64>().unwrap()
                    } else {
                        term.parse::<f64>().unwrap()
                    }
                }
            };
            sign * value
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn published_calcite_geometry_expands_to_six_formula_units() {
        let crystal = Crystal::calcite();
        assert_eq!(
            crystal
                .atoms
                .iter()
                .filter(|a| a.element == Element::Ca)
                .count(),
            6
        );
        assert_eq!(
            crystal
                .atoms
                .iter()
                .filter(|a| a.element == Element::C)
                .count(),
            6
        );
        assert_eq!(
            crystal
                .atoms
                .iter()
                .filter(|a| a.element == Element::O)
                .count(),
            18
        );
        let volume = crystal.axes[0].cross(crystal.axes[1]).dot(crystal.axes[2]);
        assert!((volume - 368.373).abs() < 0.01);
        let ion = crystal.carbonate();
        assert_eq!(ion.atoms.len(), 4);
        assert_eq!(ion.bonds.len(), 3);
    }
}
