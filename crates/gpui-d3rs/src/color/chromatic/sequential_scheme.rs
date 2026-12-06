use super::sequential_scale::SequentialScale;
use crate::color::hcl::Hcl;

pub struct SequentialScheme;

impl SequentialScheme {
    pub fn blues() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(220.0, 8.0, 97.0),
                Hcl::new(217.0, 26.0, 91.0),
                Hcl::new(212.0, 42.0, 84.0),
                Hcl::new(207.0, 54.0, 76.0),
                Hcl::new(202.0, 62.0, 67.0),
                Hcl::new(197.0, 70.0, 56.0),
                Hcl::new(192.0, 78.0, 44.0),
                Hcl::new(187.0, 85.0, 32.0),
                Hcl::new(182.0, 92.0, 20.0),
                Hcl::new(177.0, 98.0, 10.0),
            ],
            "Blues",
        )
    }

    pub fn greens() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(150.0, 8.0, 97.0),
                Hcl::new(153.0, 22.0, 91.0),
                Hcl::new(156.0, 35.0, 84.0),
                Hcl::new(160.0, 47.0, 76.0),
                Hcl::new(165.0, 57.0, 67.0),
                Hcl::new(170.0, 65.0, 56.0),
                Hcl::new(175.0, 73.0, 44.0),
                Hcl::new(180.0, 80.0, 32.0),
                Hcl::new(185.0, 87.0, 20.0),
                Hcl::new(190.0, 94.0, 10.0),
            ],
            "Greens",
        )
    }

    pub fn reds() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(0.0, 8.0, 97.0),
                Hcl::new(3.0, 25.0, 91.0),
                Hcl::new(7.0, 40.0, 84.0),
                Hcl::new(12.0, 52.0, 76.0),
                Hcl::new(18.0, 62.0, 67.0),
                Hcl::new(25.0, 70.0, 56.0),
                Hcl::new(32.0, 77.0, 44.0),
                Hcl::new(40.0, 83.0, 32.0),
                Hcl::new(50.0, 88.0, 20.0),
                Hcl::new(60.0, 93.0, 10.0),
            ],
            "Reds",
        )
    }

    pub fn purples() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(270.0, 8.0, 97.0),
                Hcl::new(266.0, 22.0, 91.0),
                Hcl::new(262.0, 35.0, 84.0),
                Hcl::new(258.0, 47.0, 76.0),
                Hcl::new(254.0, 57.0, 67.0),
                Hcl::new(250.0, 65.0, 56.0),
                Hcl::new(246.0, 73.0, 44.0),
                Hcl::new(242.0, 80.0, 32.0),
                Hcl::new(238.0, 87.0, 20.0),
                Hcl::new(234.0, 94.0, 10.0),
            ],
            "Purples",
        )
    }

    pub fn oranges() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(35.0, 8.0, 97.0),
                Hcl::new(33.0, 22.0, 91.0),
                Hcl::new(31.0, 35.0, 84.0),
                Hcl::new(29.0, 47.0, 76.0),
                Hcl::new(28.0, 57.0, 67.0),
                Hcl::new(27.0, 65.0, 56.0),
                Hcl::new(26.0, 73.0, 44.0),
                Hcl::new(25.0, 80.0, 32.0),
                Hcl::new(24.0, 87.0, 20.0),
                Hcl::new(23.0, 94.0, 10.0),
            ],
            "Oranges",
        )
    }

    pub fn viridis() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(276.0, 68.0, 6.0),
                Hcl::new(264.0, 65.0, 17.0),
                Hcl::new(253.0, 62.0, 24.0),
                Hcl::new(242.0, 58.0, 30.0),
                Hcl::new(232.0, 53.0, 36.0),
                Hcl::new(222.0, 49.0, 42.0),
                Hcl::new(212.0, 47.0, 49.0),
                Hcl::new(202.0, 48.0, 55.0),
                Hcl::new(192.0, 52.0, 62.0),
                Hcl::new(181.0, 59.0, 69.0),
                Hcl::new(170.0, 68.0, 77.0),
                Hcl::new(158.0, 78.0, 85.0),
                Hcl::new(145.0, 89.0, 92.0),
            ],
            "Viridis",
        )
    }

    pub fn magma() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(320.0, 72.0, 1.0),
                Hcl::new(310.0, 73.0, 8.0),
                Hcl::new(300.0, 72.0, 14.0),
                Hcl::new(290.0, 70.0, 20.0),
                Hcl::new(280.0, 68.0, 26.0),
                Hcl::new(270.0, 65.0, 33.0),
                Hcl::new(260.0, 62.0, 41.0),
                Hcl::new(250.0, 59.0, 50.0),
                Hcl::new(40.0, 65.0, 61.0),
                Hcl::new(45.0, 70.0, 72.0),
                Hcl::new(50.0, 75.0, 82.0),
                Hcl::new(55.0, 80.0, 91.0),
                Hcl::new(60.0, 85.0, 98.0),
            ],
            "Magma",
        )
    }

    pub fn inferno() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(260.0, 72.0, 1.0),
                Hcl::new(250.0, 72.0, 6.0),
                Hcl::new(40.0, 70.0, 12.0),
                Hcl::new(35.0, 68.0, 18.0),
                Hcl::new(30.0, 66.0, 25.0),
                Hcl::new(25.0, 64.0, 33.0),
                Hcl::new(20.0, 62.0, 41.0),
                Hcl::new(15.0, 60.0, 50.0),
                Hcl::new(10.0, 58.0, 59.0),
                Hcl::new(5.0, 55.0, 68.0),
                Hcl::new(55.0, 50.0, 77.0),
                Hcl::new(60.0, 45.0, 86.0),
                Hcl::new(65.0, 40.0, 98.0),
            ],
            "Inferno",
        )
    }

    pub fn plasma() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(280.0, 72.0, 3.0),
                Hcl::new(270.0, 70.0, 12.0),
                Hcl::new(260.0, 68.0, 19.0),
                Hcl::new(250.0, 66.0, 26.0),
                Hcl::new(240.0, 64.0, 33.0),
                Hcl::new(230.0, 62.0, 40.0),
                Hcl::new(220.0, 60.0, 48.0),
                Hcl::new(210.0, 60.0, 56.0),
                Hcl::new(200.0, 62.0, 64.0),
                Hcl::new(85.0, 68.0, 72.0),
                Hcl::new(80.0, 75.0, 80.0),
                Hcl::new(75.0, 82.0, 89.0),
                Hcl::new(70.0, 88.0, 98.0),
            ],
            "Plasma",
        )
    }

    pub fn turbo() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(260.0, 82.0, 10.0),
                Hcl::new(240.0, 75.0, 20.0),
                Hcl::new(210.0, 70.0, 30.0),
                Hcl::new(180.0, 65.0, 40.0),
                Hcl::new(150.0, 60.0, 50.0),
                Hcl::new(120.0, 55.0, 60.0),
                Hcl::new(90.0, 50.0, 70.0),
                Hcl::new(60.0, 55.0, 80.0),
                Hcl::new(40.0, 70.0, 90.0),
                Hcl::new(20.0, 85.0, 97.0),
            ],
            "Turbo",
        )
    }

    pub fn bu_pu() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(250.0, 5.0, 95.0),
                Hcl::new(260.0, 25.0, 80.0),
                Hcl::new(270.0, 50.0, 55.0),
                Hcl::new(280.0, 60.0, 35.0),
                Hcl::new(290.0, 50.0, 15.0),
            ],
            "BuPu",
        )
    }

    pub fn cubehelix() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(260.0, 80.0, 5.0),
                Hcl::new(250.0, 75.0, 14.0),
                Hcl::new(240.0, 70.0, 23.0),
                Hcl::new(230.0, 65.0, 32.0),
                Hcl::new(220.0, 60.0, 41.0),
                Hcl::new(210.0, 55.0, 50.0),
                Hcl::new(200.0, 50.0, 59.0),
                Hcl::new(190.0, 45.0, 68.0),
                Hcl::new(180.0, 40.0, 77.0),
                Hcl::new(170.0, 35.0, 86.0),
                Hcl::new(160.0, 30.0, 95.0),
            ],
            "Cubehelix",
        )
    }

    /// Cyclic rainbow approximating `d3.interpolateRainbow` (hue sweep at
    /// fixed chroma/lightness; endpoints meet so sampling wraps cleanly).
    pub fn rainbow() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(0.0, 70.0, 55.0),
                Hcl::new(30.0, 70.0, 55.0),
                Hcl::new(60.0, 70.0, 55.0),
                Hcl::new(90.0, 70.0, 55.0),
                Hcl::new(120.0, 70.0, 55.0),
                Hcl::new(150.0, 70.0, 55.0),
                Hcl::new(180.0, 70.0, 55.0),
                Hcl::new(210.0, 70.0, 55.0),
                Hcl::new(240.0, 70.0, 55.0),
                Hcl::new(270.0, 70.0, 55.0),
                Hcl::new(300.0, 70.0, 55.0),
                Hcl::new(330.0, 70.0, 55.0),
                Hcl::new(360.0, 70.0, 55.0),
            ],
            "Rainbow",
        )
    }

    pub fn cividis() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(260.0, 35.0, 12.0),
                Hcl::new(250.0, 28.0, 24.0),
                Hcl::new(240.0, 20.0, 36.0),
                Hcl::new(220.0, 12.0, 48.0),
                Hcl::new(110.0, 18.0, 60.0),
                Hcl::new(95.0, 35.0, 72.0),
                Hcl::new(90.0, 55.0, 84.0),
                Hcl::new(85.0, 75.0, 94.0),
            ],
            "Cividis",
        )
    }

    pub fn yl_gn_bu() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(102.0, 18.0, 98.0),
                Hcl::new(112.0, 35.0, 90.0),
                Hcl::new(140.0, 46.0, 80.0),
                Hcl::new(175.0, 50.0, 68.0),
                Hcl::new(205.0, 54.0, 55.0),
                Hcl::new(235.0, 58.0, 40.0),
                Hcl::new(265.0, 55.0, 22.0),
            ],
            "YlGnBu",
        )
    }

    pub fn yl_or_rd() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(98.0, 25.0, 98.0),
                Hcl::new(88.0, 52.0, 90.0),
                Hcl::new(72.0, 68.0, 80.0),
                Hcl::new(55.0, 76.0, 68.0),
                Hcl::new(38.0, 82.0, 55.0),
                Hcl::new(24.0, 84.0, 42.0),
                Hcl::new(12.0, 72.0, 26.0),
            ],
            "YlOrRd",
        )
    }

    pub fn warm() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(300.0, 65.0, 30.0),
                Hcl::new(330.0, 72.0, 42.0),
                Hcl::new(0.0, 78.0, 54.0),
                Hcl::new(35.0, 80.0, 66.0),
                Hcl::new(70.0, 78.0, 78.0),
                Hcl::new(105.0, 72.0, 88.0),
            ],
            "Warm",
        )
    }

    pub fn cool() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(300.0, 65.0, 30.0),
                Hcl::new(265.0, 68.0, 44.0),
                Hcl::new(230.0, 66.0, 56.0),
                Hcl::new(195.0, 64.0, 68.0),
                Hcl::new(160.0, 66.0, 80.0),
                Hcl::new(125.0, 70.0, 88.0),
            ],
            "Cool",
        )
    }

    pub fn sinebow() -> SequentialScale {
        SequentialScale::new(
            (0..=12)
                .map(|i| {
                    let t = f64::from(i) / 12.0;
                    let rad = (0.5 - t) * std::f64::consts::PI;
                    let r = rad.sin().powi(2);
                    let g = (rad + std::f64::consts::PI / 3.0).sin().powi(2);
                    let b = (rad + 2.0 * std::f64::consts::PI / 3.0).sin().powi(2);
                    Hcl::from_rgb(&crate::color::D3Color::from_rgb_f32(
                        r as f32, g as f32, b as f32,
                    ))
                })
                .collect(),
            "Sinebow",
        )
    }

    pub fn greys() -> SequentialScale {
        SequentialScale::new(
            vec![
                Hcl::new(0.0, 0.0, 98.0),
                Hcl::new(0.0, 0.0, 80.0),
                Hcl::new(0.0, 0.0, 60.0),
                Hcl::new(0.0, 0.0, 40.0),
                Hcl::new(0.0, 0.0, 20.0),
                Hcl::new(0.0, 0.0, 4.0),
            ],
            "Greys",
        )
    }

    pub fn get(name: &str) -> Option<SequentialScale> {
        match name {
            "Blues" => Some(Self::blues()),
            "Greens" => Some(Self::greens()),
            "Reds" => Some(Self::reds()),
            "Purples" => Some(Self::purples()),
            "Oranges" => Some(Self::oranges()),
            "Viridis" => Some(Self::viridis()),
            "Magma" => Some(Self::magma()),
            "Inferno" => Some(Self::inferno()),
            "Plasma" => Some(Self::plasma()),
            "Turbo" => Some(Self::turbo()),
            "BuPu" => Some(Self::bu_pu()),
            "Cubehelix" => Some(Self::cubehelix()),
            "Rainbow" => Some(Self::rainbow()),
            "Cividis" => Some(Self::cividis()),
            "YlGnBu" => Some(Self::yl_gn_bu()),
            "YlOrRd" => Some(Self::yl_or_rd()),
            "Warm" => Some(Self::warm()),
            "Cool" => Some(Self::cool()),
            "Sinebow" => Some(Self::sinebow()),
            "Greys" | "Grays" => Some(Self::greys()),
            _ => None,
        }
    }
}
