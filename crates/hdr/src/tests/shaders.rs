use std::collections::BTreeSet;

use crate::testing;
use crate::{
    BT709_LUMA, BT709_TO_BT2020, BT709_TO_LMS, BT2020_LUMA, BT2020_TO_BT709, CmVersion,
    DETAIL_ACROSS, DETAIL_DOWN, DETAIL_EDGES, Fit, GAMUT_HUES, GAMUT_INTENSITIES, Gamut, HLG_A,
    HLG_B, HLG_C, HLG_GAMMA, HLG_PEAK_NITS, ICTCP_TO_LMS, KNEE, LMS_TO_BT709, LMS_TO_ICTCP,
    P3_TO_BT709, P3_TO_BT2020, PQ_C1, PQ_C2, PQ_C3, PQ_M1, PQ_M2, PQ_PEAK_NITS, Primaries,
    REFERENCE_WHITE_NITS, SIX_VECTOR_HUES, SQUEEZE_FROM, SceneCurve, ShaderParams, ShotCurve,
    ShotFit, TV_GAMMA, ToneCurve, Trim, bt709_to_bt2020, bt2020_to_bt709, hlg_nits_to_scene,
    hlg_scene_to_nits, hlg_to_scene, nits_to_pq, pq_to_nits, reinhard, scene_to_hlg, srgb_decode,
    srgb_encode, tone_map,
};
#[cfg(target_os = "macos")]
use crate::{SCENE_PARAMS, SHOT_PARAMS, TONE_PARAMS};

use super::*;

/// Each constant, as both preludes give its value: a number, a vector, a
/// matrix's columns, or a list of numbers.
fn constants() -> Vec<(&'static str, Vec<f32>)> {
    let columns = |rows: [[f32; 3]; 3]| (0..3).flat_map(|c| rows.map(|row| row[c])).collect();
    vec![
        ("REFERENCE_WHITE_NITS", vec![REFERENCE_WHITE_NITS]),
        ("HLG_PEAK_NITS", vec![HLG_PEAK_NITS]),
        ("HLG_GAMMA", vec![HLG_GAMMA]),
        ("TV_GAMMA", vec![TV_GAMMA]),
        ("KNEE", vec![KNEE]),
        ("PQ_PEAK_NITS", vec![PQ_PEAK_NITS]),
        ("PQ_M1", vec![PQ_M1]),
        ("PQ_M2", vec![PQ_M2]),
        ("PQ_C1", vec![PQ_C1]),
        ("PQ_C2", vec![PQ_C2]),
        ("PQ_C3", vec![PQ_C3]),
        ("HLG_A", vec![HLG_A]),
        ("HLG_B", vec![HLG_B]),
        ("HLG_C", vec![HLG_C]),
        ("DETAIL_EDGES", vec![DETAIL_EDGES]),
        ("SQUEEZE_FROM", vec![SQUEEZE_FROM]),
        ("GAMUT_INTENSITIES", vec![GAMUT_INTENSITIES]),
        ("GAMUT_HUES", vec![GAMUT_HUES]),
        ("BT2020_LUMA", BT2020_LUMA.to_vec()),
        ("BT709_LUMA", BT709_LUMA.to_vec()),
        ("BT2020_TO_BT709", columns(BT2020_TO_BT709)),
        ("BT709_TO_BT2020", columns(BT709_TO_BT2020)),
        ("P3_TO_BT2020", columns(P3_TO_BT2020)),
        ("P3_TO_BT709", columns(P3_TO_BT709)),
        ("BT709_TO_LMS", columns(BT709_TO_LMS)),
        ("LMS_TO_BT709", columns(LMS_TO_BT709)),
        ("LMS_TO_ICTCP", columns(LMS_TO_ICTCP)),
        ("ICTCP_TO_LMS", columns(ICTCP_TO_LMS)),
        ("SIX_VECTOR_HUES", SIX_VECTOR_HUES.to_vec()),
        ("DETAIL_ACROSS", DETAIL_ACROSS.to_vec()),
        ("DETAIL_DOWN", DETAIL_DOWN.to_vec()),
    ]
}

/// The numbers `prelude` sets the constant `name` to, if it declares it.
fn declared(prelude: &str, name: &str) -> Option<Vec<f32>> {
    prelude.lines().find_map(|line| {
        let (left, right) = line.split_once(" = ")?;
        let mut words = left.split_whitespace();
        matches!(words.next(), Some("constant" | "const")).then_some(())?;
        words
            .any(|word| word.trim_end_matches(':').split('[').next() == Some(name))
            .then_some(())?;
        let numbers = right
            .split(|c: char| "(){},;".contains(c) || c.is_whitespace())
            .filter_map(|word| word.parse().ok())
            .collect();
        Some(numbers)
    })
}

#[test]
fn each_prelude_sets_each_constant_to_the_crates_value() {
    for (language, prelude) in [("Metal", METAL), ("WGSL", WGSL)] {
        for (name, value) in constants() {
            let bits = |numbers: &[f32]| numbers.iter().map(|n| n.to_bits()).collect::<Vec<_>>();
            let set = declared(prelude, name).unwrap_or_else(|| panic!("{language} has no {name}"));
            assert_eq!(bits(&set), bits(&value), "{language}'s {name}: {set:?}");
        }
    }
}

#[test]
fn each_prelude_has_every_constant_of_the_crate() {
    let named: BTreeSet<_> = include_str!("../constants.rs")
        .lines()
        .filter_map(|line| line.strip_prefix("pub const ")?.split(':').next())
        .collect();
    let checked: BTreeSet<_> = constants().into_iter().map(|(name, _)| name).collect();
    assert_eq!(named, checked, "the constants these tests check");
    for (language, prelude) in [("Metal", METAL), ("WGSL", WGSL)] {
        for name in &named {
            assert!(
                declared(prelude, name).is_some(),
                "{language} has no {name}"
            );
        }
    }
}

#[test]
fn a_prelude_without_a_constant_or_with_another_value_is_told_apart() {
    let line = "constant float3 BT709_LUMA = float3(0.2126, 0.7152, 0.0722);";
    assert_eq!(declared(line, "BT709_LUMA"), Some(BT709_LUMA.to_vec()));
    assert_eq!(declared(line, "BT2020_LUMA"), None);
    let wgsl = "const KNEE: f32 = 0.75;";
    assert_eq!(declared(wgsl, "KNEE"), Some(vec![0.75]));
    assert_ne!(declared(wgsl, "KNEE"), Some(vec![KNEE]));
    // Only declarations, not a constant a function sets the same way.
    assert_eq!(declared("  float KNEE = 0.5;", "KNEE"), None);
}

#[test]
fn each_preludes_names_are_read_from_it() {
    let metal = super::declared(METAL);
    for name in [
        "REFERENCE_WHITE_NITS",
        "BT709_TO_BT2020",
        "pq_to_nits",
        "tone_mapped",
    ] {
        assert!(metal.contains(name), "Metal's {name}");
    }
    for name in ["DoviParams", "dovi_reshape", "dovi_light"] {
        assert!(metal.contains(name), "Metal's {name}");
    }
    assert!(
        !metal.contains("metal") && !metal.contains("float3"),
        "{metal:?}"
    );
    let wgsl = super::declared(WGSL);
    for name in [
        "KNEE",
        "BT2020_LUMA",
        "param32",
        "tone_mapped",
        "shot_tone_map",
    ] {
        assert!(wgsl.contains(name), "WGSL's {name}");
    }
    assert!(!wgsl.contains("f32"), "{wgsl:?}");
}

#[test]
fn a_shader_that_writes_the_preludes_again_is_told_apart() {
    let copy = "// Its own.\nconstant float KNEE = 0.5;\nfloat3 pq_to_nits(float3 signal) {\n  \
                return signal;\n}\nkernel void run(device float *out [[buffer(0)]]) {}\n";
    assert_eq!(repeated(copy, METAL), ["KNEE", "pq_to_nits"]);
    let own = "constant uint PQ = 1;\nkernel void run(device float *out [[buffer(0)]]) {\n  \
               out[0] = nits_to_pq(REFERENCE_WHITE_NITS);\n}\n";
    assert_eq!(repeated(own, METAL), Vec::<&str>::new());
    let wgsl_copy = "const KNEE: f32 = 0.5;\n@compute @workgroup_size(1)\nfn tone_map(x: f32) {}\n";
    assert_eq!(repeated(wgsl_copy, WGSL), ["KNEE", "tone_map"]);
}

#[test]
fn a_shader_is_compiled_after_its_prelude() {
    assert!(metal("kernel void k() {}").starts_with(METAL));
    assert!(metal("kernel void k() {}").ends_with("kernel void k() {}"));
    assert!(wgsl("fn f() {}").starts_with(WGSL));
    assert!(METAL.starts_with("#include <metal_stdlib>"));
}

/// What a test kernel runs on each sample, by its number in the kernels.
/// Only macOS runs the kernels: elsewhere they're read and checked alone.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Function {
    PqToNits,
    PqToNits3,
    NitsToPq,
    HlgToScene,
    SceneToHlg,
    SrgbEncode,
    SrgbDecode,
    HlgToNits,
    HlgSceneToNits,
    HlgNitsToScene,
    Bt709ToBt2020,
    Bt2020ToBt709,
    ToneMap,
    SceneToneMap,
    ShotToneMap,
    Bt2390ToneMap,
    ToneMapped,
    DoviLight,
    ShotDetailDifference,
    ShotDetail,
    GamutSqueezed,
}

use Function::*;

/// Those Metal's prelude has.
#[cfg(target_os = "macos")]
const IN_METAL: [Function; 21] = [
    PqToNits,
    PqToNits3,
    NitsToPq,
    HlgToScene,
    SceneToHlg,
    SrgbEncode,
    SrgbDecode,
    HlgToNits,
    HlgSceneToNits,
    HlgNitsToScene,
    Bt709ToBt2020,
    Bt2020ToBt709,
    ToneMap,
    SceneToneMap,
    ShotToneMap,
    Bt2390ToneMap,
    ToneMapped,
    DoviLight,
    ShotDetailDifference,
    ShotDetail,
    GamutSqueezed,
];

/// Those WGSL's prelude has.
#[cfg(target_os = "macos")]
const IN_WGSL: [Function; 14] = [
    PqToNits3,
    NitsToPq,
    SceneToHlg,
    HlgToNits,
    Bt709ToBt2020,
    Bt2020ToBt709,
    ToneMap,
    SceneToneMap,
    ShotToneMap,
    Bt2390ToneMap,
    ToneMapped,
    ShotDetailDifference,
    ShotDetail,
    GamutSqueezed,
];

/// The kernel that runs a function of Metal's prelude on each sample.
#[cfg(target_os = "macos")]
const METAL_KERNEL: &str = r#"
struct Look {
  float headroom;
  float peak;
  uint which;
  float gamut_white;
  float scene[20];
  float shot[32];
  float tone[32];
  float4 detail;
};

kernel void run(device const float4 *samples [[buffer(0)]],
                device float4 *results [[buffer(1)]],
                constant Look &look [[buffer(2)]],
                constant DoviParams &dovi [[buffer(3)]],
                texture2d<float> gamut [[texture(0)]],
                uint i [[thread_position_in_grid]]) {
  float3 v = samples[i].xyz;
  float3 r = float3(0.0);
  switch (look.which) {
    case 0: r = float3(pq_to_nits(v.x), pq_to_nits(v.y), pq_to_nits(v.z)); break;
    case 1: r = pq_to_nits(v); break;
    case 2: r = float3(nits_to_pq(v.x), nits_to_pq(v.y), nits_to_pq(v.z)); break;
    case 3: r = float3(hlg_to_scene(v.x), hlg_to_scene(v.y), hlg_to_scene(v.z)); break;
    case 4: r = float3(scene_to_hlg(v.x), scene_to_hlg(v.y), scene_to_hlg(v.z)); break;
    case 5: r = float3(srgb_encode(v.x), srgb_encode(v.y), srgb_encode(v.z)); break;
    case 6: r = float3(srgb_decode(v.x), srgb_decode(v.y), srgb_decode(v.z)); break;
    case 7: r = hlg_to_nits(v); break;
    case 8: r = hlg_scene_to_nits(v); break;
    case 9: r = hlg_nits_to_scene(v); break;
    case 10: r = BT709_TO_BT2020 * v; break;
    case 11: r = BT2020_TO_BT709 * v; break;
    case 12: r = tone_map(v, KNEE, look.headroom, look.peak); break;
    case 13: r = scene_tone_map(v, look.headroom, look.scene); break;
    case 14: r = shot_tone_map(v, look.shot, look.detail.xy); break;
    case 15: r = bt2390_tone_map(v, look.tone); break;
    case 16:
      r = tone_mapped(v, look.headroom, look.peak, look.scene, look.shot, look.tone,
                      look.detail.xy);
      break;
    case 17: r = dovi_light(v, dovi); break;
    case 18: r = float3(shot_detail_difference(v, look.shot), 0.0, 0.0); break;
    case 19: r = float3(shot_detail(v.x, float4(v.y, v.z, v.x, v.y)), 0.0); break;
    case 20: r = gamut_squeezed(v, look.gamut_white, gamut); break;
  }
  results[i] = float4(r, 0.0);
}
"#;

/// The kernel that runs a function of WGSL's prelude on each sample.
const WGSL_KERNEL: &str = r#"
struct Look {
    headroom: f32,
    peak: f32,
    which: u32,
    gamut_white: f32,
    scene: array<vec4<f32>, 5>,
    shot: array<vec4<f32>, 8>,
    tone: array<vec4<f32>, 8>,
    detail: vec4<f32>,
}

@group(0) @binding(0) var<storage, read> samples: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read_write> results: array<vec4<f32>>;
@group(0) @binding(2) var<uniform> look: Look;
@group(0) @binding(3) var gamut: texture_2d<f32>;

@compute @workgroup_size(1)
fn run(@builtin(global_invocation_id) id: vec3<u32>) {
    let v = samples[id.x].xyz;
    var r = vec3<f32>(0.0);
    switch look.which {
        case 1u: { r = pq_to_nits(v); }
        case 2u: { r = vec3<f32>(nits_to_pq(v.x), nits_to_pq(v.y), nits_to_pq(v.z)); }
        case 4u: { r = vec3<f32>(scene_to_hlg(v.x), scene_to_hlg(v.y), scene_to_hlg(v.z)); }
        case 7u: { r = hlg_to_nits(v); }
        case 10u: { r = BT709_TO_BT2020 * v; }
        case 11u: { r = BT2020_TO_BT709 * v; }
        case 12u: { r = tone_map(v, KNEE, look.headroom, look.peak); }
        case 13u: { r = scene_tone_map(v, look.headroom, look.scene); }
        case 14u: { r = shot_tone_map(v, look.shot, look.detail.xy); }
        case 15u: { r = bt2390_tone_map(v, look.tone); }
        case 16u: { r = tone_mapped(v, look.headroom, look.peak, look.scene, look.shot, look.tone, look.detail.xy); }
        case 18u: { r = vec3<f32>(shot_detail_difference(v, look.shot), 0.0, 0.0); }
        case 19u: { r = vec3<f32>(shot_detail(v.x, vec4<f32>(v.y, v.z, v.x, v.y)), 0.0); }
        case 20u: { r = gamut_squeezed(v, look.gamut_white, gamut); }
        default: {}
    }
    results[id.x] = vec4<f32>(r, 0.0);
}
"#;

/// WGSL's prelude and its kernel, read and checked.
fn wgsl_module() -> (naga::Module, naga::valid::ModuleInfo) {
    let source = wgsl(WGSL_KERNEL);
    let module = naga::front::wgsl::parse_str(&source)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
    (module, info)
}

#[test]
fn wgsls_prelude_reads_and_checks() {
    let module = naga::front::wgsl::parse_str(WGSL).expect("WGSL's prelude reads");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .expect("WGSL's prelude checks");
    wgsl_module();
}

/// A screen, a video and its curves, which the curves' functions run with.
#[derive(Clone, Copy)]
struct Case {
    headroom: f32,
    /// The video's peak in nits, where it's known.
    peak: Option<f32>,
    scene: Option<SceneCurve>,
    shot: Option<ShotCurve>,
    tone: ToneCurve,
    dovi: ShaderParams,
    /// A pixel's tone detail, as `shot_detail` gives it.
    detail: [f32; 2],
}

/// What the kernels take besides the samples: `Case` as the hdr crate makes
/// it the shaders'.
#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct Look {
    headroom: f32,
    /// Relative to SDR white, 0 where it isn't known.
    peak: f32,
    which: u32,
    /// The screen's SDR white in nits where the shot's colors are
    /// squeezed into its gamut, else 0.
    gamut_white: f32,
    scene: [f32; SCENE_PARAMS],
    shot: [f32; SHOT_PARAMS],
    tone: [f32; TONE_PARAMS],
    detail: [f32; 4],
}

impl Case {
    #[cfg(target_os = "macos")]
    fn look(&self, function: Function, squeezed: bool) -> Look {
        Look {
            headroom: self.headroom,
            peak: self.peak.map_or(0.0, |nits| nits / REFERENCE_WHITE_NITS),
            which: function as u32,
            gamut_white: (self.shot)
                .filter(|_| squeezed)
                .map_or(0.0, |shot| self.shot_fit(&shot).white),
            scene: (self.scene).map_or([0.0; SCENE_PARAMS], |scene| {
                scene.params(self.headroom * REFERENCE_WHITE_NITS)
            }),
            shot: (self.shot).map_or([0.0; SHOT_PARAMS], |shot| self.shot_fit(&shot).params()),
            tone: self.tone.params(self.headroom, self.peak),
            detail: [self.detail[0], self.detail[1], 0.0, 0.0],
        }
    }

    /// How the shot's colors are squeezed into BT.709's gamut, if they are.
    fn squeeze(&self) -> Option<std::sync::Arc<crate::GamutSqueeze>> {
        self.shot?
            .squeeze(Primaries::Bt709, &mut crate::Squeezes::default())
    }

    /// `shot` fitted to the screen, whose SDR white Dolby grades at 100
    /// nits.
    fn shot_fit(&self, shot: &ShotCurve) -> ShotFit {
        shot.fitted(self.headroom * crate::GRADED_WHITE_NITS, Primaries::Bt709)
    }

    /// What `function` gives `v` on the CPU.
    fn expected(
        &self,
        function: Function,
        v: [f32; 3],
        squeeze: Option<&crate::GamutSqueeze>,
    ) -> [f32; 3] {
        let peak = self.peak.map(|nits| nits / REFERENCE_WHITE_NITS);
        match function {
            PqToNits | PqToNits3 => v.map(pq_to_nits),
            NitsToPq => v.map(nits_to_pq),
            HlgToScene => v.map(hlg_to_scene),
            SceneToHlg => v.map(scene_to_hlg),
            SrgbEncode => v.map(srgb_encode),
            SrgbDecode => v.map(srgb_decode),
            HlgToNits => hlg_scene_to_nits(v.map(hlg_to_scene)),
            HlgSceneToNits => hlg_scene_to_nits(v),
            HlgNitsToScene => hlg_nits_to_scene(v),
            Bt709ToBt2020 => bt709_to_bt2020(v),
            Bt2020ToBt709 => bt2020_to_bt709(v),
            ToneMap => tone_map(v, self.headroom, peak),
            SceneToneMap => self.scene_mapped(v),
            ShotToneMap => shot_mapped(&self.shot_fit(&self.shot.expect("a shot")), v, self.detail),
            Bt2390ToneMap => match self.tone.fitted(self.headroom, self.peak) {
                Fit::Bt2390(curve) => scaled(v, |light| curve.light(light)),
                fit => panic!("{fit:?} isn't BT.2390's"),
            },
            ToneMapped => self.tone_mapped(v),
            DoviLight => self.dovi.light(v),
            ShotDetailDifference => {
                let fit = self.shot_fit(&self.shot.expect("a shot"));
                let brightest = v[0].max(v[1]).max(v[2]);
                if brightest <= 0.0 {
                    return [0.0; 3];
                }
                let x = nits_to_pq(brightest * REFERENCE_WHITE_NITS);
                [x - fit.signal(x), 0.0, 0.0]
            }
            ShotDetail => [v[0], crate::detail::kept([v[1], v[2], v[0], v[1]]), 0.0],
            // As it is without a squeeze: the screen's white is 0.
            GamutSqueezed => {
                let white = self.shot_fit(&self.shot.expect("a shot")).white;
                squeeze.map_or(v, |squeeze| squeeze.squeezed(v, white))
            }
        }
    }

    fn scene_mapped(&self, v: [f32; 3]) -> [f32; 3] {
        let scene = self.scene.expect("a scene");
        let display = self.headroom * REFERENCE_WHITE_NITS;
        let fitted = scene
            .fitted(display)
            .expect("a scene over the screen's peak");
        let peak = scene.peak / REFERENCE_WHITE_NITS;
        scaled(v, |light| fitted.at(light / peak) * self.headroom)
    }

    fn tone_mapped(&self, v: [f32; 3]) -> [f32; 3] {
        if let Some(shot) = self.shot {
            return shot_mapped(&self.shot_fit(&shot), v, self.detail);
        }
        if self.scene.is_some() {
            return self.scene_mapped(v);
        }
        let peak = self.peak.map(|nits| nits / REFERENCE_WHITE_NITS);
        match self.tone.fitted(self.headroom, self.peak) {
            Fit::Reinhard(knee) => scaled(v, |light| reinhard(light, knee, self.headroom, peak)),
            Fit::Bt2390(curve) => scaled(v, |light| curve.light(light)),
            Fit::Shot(fit) => shot_mapped(&fit, v, [0.0; 2]),
        }
    }
}

/// `v` scaled as `curve` takes its brightest channel.
fn scaled(v: [f32; 3], curve: impl Fn(f32) -> f32) -> [f32; 3] {
    let brightest = v[0].max(v[1]).max(v[2]);
    if brightest <= 0.0 {
        return v;
    }
    v.map(|c| c * (curve(brightest) / brightest))
}

/// `v` by a shot's curve fitted to a screen, with tone detail by `detail`,
/// then its saturation and six-vector trims.
fn shot_mapped(fit: &ShotFit, v: [f32; 3], detail: [f32; 2]) -> [f32; 3] {
    let brightest = v[0].max(v[1]).max(v[2]);
    if brightest <= 0.0 {
        return v;
    }
    let [.., chroma, saturation] = fit.trims;
    let fitted = scaled(v, |light| fit.detailed_light(light, detail));
    let saturated = crate::shot::saturated(fitted, chroma, saturation, fit.peak_light);
    crate::shot::six_vectored(saturated, fit.vectors, fit.white, fit.peak_light)
}

/// A curve as a stream's HDR10+ gives it: made for 500 nits, for a scene
/// of 5,638.
fn scene() -> SceneCurve {
    let anchors = [172, 372, 552, 727, 815, 842, 872, 906, 935].map(|a| a as f32 / 1023.0);
    SceneCurve::new(500.0, 5638.2, [40.0 / 4095.0, 76.0 / 4095.0], &anchors).unwrap()
}

/// A shot whose trims for 100 and 600 nits change its colors'
/// saturation, as well as its light.
fn shot() -> ShotCurve {
    let trim = Trim::new;
    ShotCurve::new(
        [0, 1229, 2774],
        [2048, 1434, 2048],
        3079,
        &[
            trim(2081, [2602, 2079, 2580, 2300, 2500]),
            trim(2851, [2256, 2048, 2256, 1800, 2200]),
            trim(3079, [2049, 2048, 2046, 2048, 2048]),
        ],
    )
}

/// `shot`'s for CM v4's curve, its trims for 100 and 600 nits making the
/// shot's average steeper and flatter, and turning and scaling its colors'
/// chroma, each of the six its own way, made for displays of a black of
/// none and of a brighter one than a screen's.
fn cm_v4_shot() -> ShotCurve {
    let mut trims = shot().trims().to_vec();
    trims[0].black = 0;
    trims[1].black = 300;
    trims[0].mid_contrast = 2048 + 600;
    trims[1].mid_contrast = 2048 - 400;
    trims[0].vectors = [[200, 90, 128, 160, 40, 255], [100, 200, 128, 0, 150, 60]];
    trims[1].vectors = [
        [128, 160, 100, 128, 128, 128],
        [128, 128, 180, 128, 90, 128],
    ];
    ShotCurve::new([0, 1229, 2774], [2048, 1434, 2048], 3079, &trims).for_version(CmVersion::V4_0)
}

/// `shot`'s, or CM v4's, its trims for 100 and 600 nits with tone detail,
/// the first made for a display brighter in black than a screen.
fn detailed(shot: ShotCurve) -> ShotCurve {
    let mut trims = shot.trims().to_vec();
    trims[0].tone_detail = 2048;
    trims[1].tone_detail = 512;
    trims[0].black = 200;
    ShotCurve::new(shot.level1, shot.level3, shot.mastered, &trims).for_version(shot.version)
}

/// Screens, videos and curves: each of Plays' curves, with a video's peak
/// and without; a scene's, on screens dimmer and brighter than it was made
/// for; a shot's, by either curve, on screens under and between its trims,
/// with tone detail and without, mastered in BT.2020's gamut and in P3's;
/// and a frame with both, which its shot's fits.
fn cases() -> Vec<Case> {
    let plain = |headroom, peak, tone| Case {
        headroom,
        peak,
        scene: None,
        shot: None,
        tone,
        dovi: testing::reshaping().shader_params(),
        detail: [0.0; 2],
    };
    let with_scene = |headroom| Case {
        scene: Some(scene()),
        ..plain(headroom, Some(5638.2), ToneCurve::Bt2390)
    };
    let with_shot = |headroom| Case {
        shot: Some(shot()),
        ..plain(headroom, Some(1000.0), ToneCurve::Reinhard)
    };
    vec![
        plain(1.0, Some(1000.0), ToneCurve::Reinhard),
        plain(2.5, None, ToneCurve::Reinhard),
        plain(1.0, Some(4000.0), ToneCurve::Bt2390),
        plain(3.0, None, ToneCurve::Bt2390),
        plain(3.0, None, ToneCurve::DolbyStatic),
        plain(2.0, Some(1000.0), ToneCurve::DolbyStatic203),
        with_scene(1.0),
        with_scene(4.0),
        with_shot(1.0),
        with_shot(4.5),
        Case {
            shot: Some(cm_v4_shot()),
            ..with_shot(1.0)
        },
        Case {
            shot: Some(cm_v4_shot()),
            ..with_shot(4.5)
        },
        Case {
            shot: Some(detailed(shot())),
            detail: [0.02, 0.7],
            ..with_shot(1.0)
        },
        Case {
            shot: Some(detailed(cm_v4_shot())),
            detail: [-0.01, 1.0],
            ..with_shot(4.5)
        },
        Case {
            shot: Some(cm_v4_shot().mastered_in(Gamut::of_level9(2, [[0; 2]; 3]))),
            ..with_shot(1.0)
        },
        Case {
            shot: Some(shot().mastered_in(Gamut::of_level9(0, [[0; 2]; 3]))),
            ..with_shot(4.5)
        },
        Case {
            scene: Some(scene()),
            ..with_shot(2.0)
        },
        Case {
            dovi: testing::streamed_reshaping().shader_params(),
            ..plain(1.0, None, ToneCurve::Bt2390)
        },
    ]
}

#[cfg(target_os = "macos")]
impl Function {
    /// Whether it runs with `case`, as only a curve the case has is run.
    fn runs_with(self, case: &Case) -> bool {
        match self {
            SceneToneMap => case.scene.is_some(),
            Bt2390ToneMap => case.tone == ToneCurve::Bt2390,
            ShotToneMap | ShotDetailDifference | GamutSqueezed => case.shot.is_some(),
            ToneMap | ToneMapped | DoviLight => true,
            _ => false,
        }
    }

    /// The samples it's run on: signals in 0..=1, or light in nits, or
    /// relative to SDR white up to PQ's peak, or up to a screen's.
    fn samples(self) -> Vec<[f32; 3]> {
        let unit: Vec<f32> = (0..=24).map(|k| k as f32 / 24.0).collect();
        let light = [
            0.0, 1e-4, 1e-3, 0.01, 0.05, 0.1, 0.2, 0.35, 0.5, 0.7, 0.9, 1.0, 1.2, 1.5, 2.0, 2.5,
            3.0, 4.0, 5.0, 6.5, 8.0, 12.0, 20.0, 30.0, 49.26,
        ];
        let values: Vec<f32> = match self {
            NitsToPq => unit.iter().map(|v| v * PQ_PEAK_NITS).collect(),
            HlgNitsToScene => unit.iter().map(|v| v * HLG_PEAK_NITS).collect(),
            ToneMap | SceneToneMap | ShotToneMap | Bt2390ToneMap | ToneMapped
            | ShotDetailDifference => light.to_vec(),
            // Light a shot's curve gives: no brighter than a screen's
            // peak, which is in its headroom.
            GamutSqueezed => light.into_iter().filter(|&l| l <= 8.0).collect(),
            _ => unit,
        };
        let mut samples = Vec::new();
        for &r in &values {
            for &g in &values {
                for &b in &values {
                    samples.push([r, g, b]);
                }
            }
        }
        samples
    }

    /// How far off the CPU the GPU can be with `case`, as `largest_error`
    /// measures it: about twice as far as it is. The GPU's pow, exp and
    /// log are within a few ulps, and PQ's decoding on the CPU keeps a few
    /// more bits of bright light; curves through PQ make more of that, and
    /// matrices whose weights cancel more again: Dolby Vision's, and those
    /// a shot's six-vector trims take light back to RGB by. Most of all a
    /// squeeze into a screen's gamut, which takes its colors to the edge,
    /// where the most saturated are, and whose edge falls steeply with hue
    /// beside pure blue.
    fn tolerance(self, case: &Case) -> f32 {
        match self {
            GamutSqueezed => 5e-3,
            DoviLight => 1e-3,
            _ if self.cancels(case) => 1e-3,
            ToneMap | SceneToneMap | ShotToneMap | Bt2390ToneMap | ToneMapped
            | ShotDetailDifference => 1e-4,
            _ => 4e-5,
        }
    }
}

impl Function {
    /// Whether it takes light by a matrix whose weights cancel with
    /// `case`: a shot's six-vector trims, and its squeeze into BT.709's
    /// gamut, which take it through PQ to ICtCp and back to RGB. A channel
    /// near none in a bright, saturated pixel is then off by a share of the
    /// pixel's brightest channel.
    fn cancels(self, case: &Case) -> bool {
        let vectored = case
            .shot
            .is_some_and(|shot| (shot.trims().iter()).any(|trim| trim.vectors != [[128; 6]; 2]));
        matches!(self, ShotToneMap | ToneMapped) && vectored || self == GamutSqueezed
    }
}

/// The largest error of `results` from what `case` gives on the CPU, as a
/// share of the most a sample gives, or of what that sample gives, where
/// that's more than a thousandth of the most; or of its pixel's brightest
/// channel, where `function` takes light by a matrix whose weights cancel;
/// or of PQ's whole range, for a difference of two PQ signals.
fn largest_error(
    case: &Case,
    function: Function,
    samples: &[[f32; 3]],
    results: &[[f32; 3]],
) -> (f32, [f32; 3]) {
    let squeeze = case.squeeze();
    let expected: Vec<[f32; 3]> = samples
        .iter()
        .map(|&v| case.expected(function, v, squeeze.as_deref()))
        .collect();
    let most = expected
        .iter()
        .flatten()
        .fold(0.0f32, |most, v| most.max(v.abs()));
    let mut worst = (0.0f32, [0.0; 3]);
    for ((sample, want), got) in samples.iter().zip(&expected).zip(results) {
        let pixel = if function.cancels(case) {
            want.iter().fold(0.0f32, |most, w| most.max(w.abs()))
        } else if function == ShotDetailDifference {
            1.0
        } else {
            0.0
        };
        for (w, g) in want.iter().zip(got) {
            let scale = w.abs().max(most / 1000.0).max(pixel).max(f32::MIN_POSITIVE);
            let error = (w - g).abs() / scale;
            // NaN, once found, is the worst.
            if !worst.0.is_nan() && (error.is_nan() || error > worst.0) {
                worst = (error, *sample);
            }
        }
    }
    worst
}

#[test]
fn the_error_found_is_the_worst_samples() {
    let case = cases()[0];
    let samples = [[0.5; 3], [0.25, 0.5, 1.0]];
    let mut results: Vec<[f32; 3]> = samples
        .iter()
        .map(|&v| case.expected(PqToNits, v, None))
        .collect();
    assert_eq!(largest_error(&case, PqToNits, &samples, &results).0, 0.0);
    results[1][2] *= 1.01;
    let (error, sample) = largest_error(&case, PqToNits, &samples, &results);
    assert!((error - 0.01).abs() < 1e-4, "{error}");
    assert_eq!(sample, samples[1]);
    results[0][0] = f32::NAN;
    assert!(
        largest_error(&case, PqToNits, &samples, &results)
            .0
            .is_nan()
    );
}

#[cfg(target_os = "macos")]
mod gpu {
    use ::metal::{
        CompileOptions, ComputePipelineState, Device, MTLPixelFormat, MTLRegion,
        MTLResourceOptions, MTLSize, MTLStorageMode, MTLTextureUsage, NSUInteger, Texture,
        TextureDescriptor,
    };
    use test_skipped::Need;

    use super::*;

    /// The Metal device the kernels run on, if there is one.
    pub(super) fn device() -> Option<Device> {
        let device = Device::system_default();
        if device.is_none() {
            test_skipped::skip(Need::Gpu, "no Metal device");
        }
        device
    }

    /// `source`'s kernel `entry`, compiled.
    pub(super) fn kernel(device: &Device, source: &str, entry: &str) -> ComputePipelineState {
        let library = device
            .new_library_with_source(source, &CompileOptions::new())
            .unwrap_or_else(|err| panic!("{err}"));
        let function = library.get_function(entry, None).expect("the kernel");
        device
            .new_compute_pipeline_state_with_function(&function)
            .expect("a pipeline")
    }

    /// A texture of a gamut squeeze's table, or of one texel of none.
    fn gamut_texture(device: &Device, squeeze: Option<&crate::GamutSqueeze>) -> Texture {
        let table = squeeze.map_or(&[[0.0; 2]][..], |squeeze| squeeze.table());
        let (width, height) = match squeeze {
            Some(_) => (crate::HUES, crate::INTENSITIES),
            None => (1, 1),
        };
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(MTLPixelFormat::RG32Float);
        descriptor.set_width(width as NSUInteger);
        descriptor.set_height(height as NSUInteger);
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::ShaderRead);
        let texture = device.new_texture(&descriptor);
        let region = MTLRegion::new_2d(0, 0, width as NSUInteger, height as NSUInteger);
        let row = (width * size_of::<[f32; 2]>()) as NSUInteger;
        texture.replace_region(region, 0, table.as_ptr().cast(), row);
        texture
    }

    /// What `kernel` gives each sample with `look`, the shot's colors
    /// squeezed by `squeeze`.
    pub(super) fn run(
        device: &Device,
        kernel: &ComputePipelineState,
        samples: &[[f32; 3]],
        look: &Look,
        dovi: &ShaderParams,
        squeeze: Option<&crate::GamutSqueeze>,
    ) -> Vec<[f32; 3]> {
        let shared = MTLResourceOptions::StorageModeShared;
        let buffer = |bytes: &[u8]| {
            device.new_buffer_with_data(bytes.as_ptr().cast(), bytes.len() as NSUInteger, shared)
        };
        let four: Vec<[f32; 4]> = samples.iter().map(|&[r, g, b]| [r, g, b, 0.0]).collect();
        let size = four.len() * size_of::<[f32; 4]>();
        // SAFETY: `four` is plain f32s, `size` bytes of them.
        let input = buffer(unsafe { std::slice::from_raw_parts(four.as_ptr().cast(), size) });
        let output = device.new_buffer(size as NSUInteger, shared);
        // SAFETY: `Look` is plain f32s and a u32, with no padding.
        let look = buffer(unsafe {
            std::slice::from_raw_parts((look as *const Look).cast(), size_of::<Look>())
        });
        let dovi = buffer(dovi.as_bytes());
        // How long the samples and the results are, for a kernel that asks.
        let sizes = buffer(&[size as u32; 2].map(u32::to_ne_bytes).concat());
        let queue = device.new_command_queue();
        let commands = queue.new_command_buffer();
        let encoder = commands.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(kernel);
        for (index, buffer) in [&input, &output, &look, &dovi, &sizes]
            .into_iter()
            .enumerate()
        {
            encoder.set_buffer(index as NSUInteger, Some(buffer), 0);
        }
        let gamut = gamut_texture(device, squeeze);
        encoder.set_texture(0, Some(&gamut));
        let groups = MTLSize::new(four.len() as NSUInteger, 1, 1);
        encoder.dispatch_thread_groups(groups, MTLSize::new(1, 1, 1));
        encoder.end_encoding();
        commands.commit();
        commands.wait_until_completed();
        // SAFETY: the output holds a float4 for each sample, which the
        // finished pass wrote.
        let results =
            unsafe { std::slice::from_raw_parts(output.contents().cast::<[f32; 4]>(), four.len()) };
        results.iter().map(|&[r, g, b, _]| [r, g, b]).collect()
    }

    /// WGSL's prelude and its kernel in Metal's words, its buffers in the
    /// order Metal's kernel takes them, then how long the samples and
    /// results are.
    pub(super) fn wgsl_as_metal() -> (String, String) {
        use naga::back::msl;
        let (module, info) = wgsl_module();
        let target = |binding: u32| match binding {
            0..=2 => msl::BindTarget {
                buffer: Some(binding as u8),
                mutable: binding == 1,
                ..Default::default()
            },
            _ => msl::BindTarget {
                texture: Some(0),
                ..Default::default()
            },
        };
        let resources = (0..4)
            .map(|binding| (naga::ResourceBinding { group: 0, binding }, target(binding)))
            .collect();
        let options = msl::Options {
            lang_version: (2, 4),
            per_entry_point_map: [(
                "run".to_string(),
                msl::EntryPointResources {
                    resources,
                    sizes_buffer: Some(4),
                    ..Default::default()
                },
            )]
            .into(),
            fake_missing_bindings: false,
            ..Default::default()
        };
        let pipeline = msl::PipelineOptions::default();
        let (source, translation) =
            msl::write_string(&module, &info, &options, &pipeline).expect("WGSL as Metal");
        let entry = translation.entry_point_names[0]
            .clone()
            .expect("its kernel");
        (source, entry)
    }
}

/// Each of `functions` run by `kernel` on the GPU, against the CPU, with
/// each case it runs with.
#[cfg(target_os = "macos")]
fn check(
    language: &str,
    device: &::metal::Device,
    kernel: &::metal::ComputePipelineState,
    functions: &[Function],
) {
    let cases = cases();
    let mut off = Vec::new();
    for &function in functions {
        let samples = function.samples();
        let mut runs: Vec<usize> = (0..cases.len())
            .filter(|&at| function.runs_with(&cases[at]))
            .collect();
        // Those that take no curve run with the first case alone.
        if runs.is_empty() {
            runs.push(0);
        }
        for at in runs {
            let case = &cases[at];
            let squeeze = case.squeeze();
            let look = case.look(function, squeeze.is_some());
            let results = gpu::run(
                device,
                kernel,
                &samples,
                &look,
                &case.dovi,
                squeeze.as_deref(),
            );
            let (error, sample) = largest_error(case, function, &samples, &results);
            if std::env::var_os("HDR_SHADER_ERRORS").is_some() {
                eprintln!("{language} {function:?} case {at}: {error:e} at {sample:?}");
            }
            if error.is_nan() || error > function.tolerance(case) {
                off.push(format!(
                    "{function:?}, case {at}: off by {error} at {sample:?}"
                ));
            }
        }
    }
    assert!(
        off.is_empty(),
        "{language}'s prelude is off the CPU:\n{}",
        off.join("\n")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn metals_prelude_gives_what_the_crate_gives() {
    let Some(device) = gpu::device() else { return };
    let kernel = gpu::kernel(&device, &metal(METAL_KERNEL), "run");
    check("Metal", &device, &kernel, &IN_METAL);
}

#[cfg(target_os = "macos")]
#[test]
fn wgsls_prelude_gives_what_the_crate_gives() {
    let Some(device) = gpu::device() else { return };
    let (source, entry) = gpu::wgsl_as_metal();
    let kernel = gpu::kernel(&device, &source, &entry);
    check("WGSL", &device, &kernel, &IN_WGSL);
}

/// Each pixel's tone detail read back, in Metal's words, after the
/// prelude's blur (`shot_detail_blur`).
#[cfg(target_os = "macos")]
const METAL_DETAIL_KERNEL: &str = r#"
kernel void detail_at(texture2d<float> blurred [[texture(0)]],
                      texture2d<float, access::write> out [[texture(2)]],
                      uint2 at [[thread_position_in_grid]]) {
  float2 size = float2(blurred.get_width(), blurred.get_height());
  out.write(float4(shot_detail_at(blurred, (float2(at) + 0.5) / size), 0.0, 0.0), at);
}
"#;

/// The same in WGSL's, its blur a kernel of the prelude's
/// `shot_detail_blurred`.
#[cfg(target_os = "macos")]
const WGSL_DETAIL_KERNEL: &str = r#"
@group(0) @binding(0) var differences: texture_2d<f32>;
@group(0) @binding(1) var blurred: texture_storage_2d<r32float, write>;
@group(0) @binding(2) var<uniform> down: vec4<u32>;
@group(0) @binding(3) var linear: sampler;
@group(0) @binding(4) var detail: texture_storage_2d<rgba32float, write>;

@compute @workgroup_size(1)
fn shot_detail_blur(@builtin(global_invocation_id) id: vec3<u32>) {
    let at = vec2<i32>(id.xy);
    let sum = shot_detail_blurred(differences, at, down.x != 0u);
    textureStore(blurred, at, vec4<f32>(sum, 0.0, 0.0, 0.0));
}

@compute @workgroup_size(1)
fn detail_at(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(differences));
    let d = shot_detail_at(differences, linear, (vec2<f32>(id.xy) + 0.5) / size);
    textureStore(detail, vec2<i32>(id.xy), vec4<f32>(d, 0.0, 0.0));
}
"#;

/// A picture's differences for tone detail: a ramp, stripes and an edge.
#[cfg(target_os = "macos")]
fn differences(width: usize, height: usize) -> Vec<f32> {
    (0..width * height)
        .map(|i| {
            let (x, y) = (i % width, i / width);
            let stripes = if (x + y) % 3 == 0 { 0.05 } else { -0.02 };
            let edge = if x > width / 2 { 0.8 } else { 0.0 };
            0.01 * y as f32 + stripes + edge
        })
        .collect()
}

#[cfg(target_os = "macos")]
mod detail_gpu {
    use ::metal::{
        CompileOptions, ComputePipelineState, Device, MTLPixelFormat, MTLRegion,
        MTLSamplerAddressMode, MTLSamplerMinMagFilter, MTLSize, MTLStorageMode, MTLTextureUsage,
        NSUInteger, SamplerDescriptor, Texture, TextureDescriptor,
    };

    use super::*;

    /// `source`'s blur and read back, compiled.
    pub(super) fn kernels(
        device: &Device,
        source: &str,
        [blur, detail_at]: [&str; 2],
    ) -> [ComputePipelineState; 2] {
        let library = device
            .new_library_with_source(source, &CompileOptions::new())
            .unwrap_or_else(|err| panic!("{err}"));
        [blur, detail_at].map(|entry| {
            let function = library.get_function(entry, None).expect("the kernel");
            device
                .new_compute_pipeline_state_with_function(&function)
                .expect("a pipeline")
        })
    }

    fn texture(
        device: &Device,
        format: MTLPixelFormat,
        (width, height): (usize, usize),
    ) -> Texture {
        let descriptor = TextureDescriptor::new();
        descriptor.set_pixel_format(format);
        descriptor.set_width(width as NSUInteger);
        descriptor.set_height(height as NSUInteger);
        descriptor.set_storage_mode(MTLStorageMode::Shared);
        descriptor.set_usage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        device.new_texture(&descriptor)
    }

    /// Each pixel's blur and share kept, as `kernels` give them for a
    /// picture of `differences`, its blur kept in half floats, as a
    /// renderer keeps it.
    pub(super) fn detail(
        device: &Device,
        [blur, detail_at]: &[ComputePipelineState; 2],
        (width, height): (usize, usize),
        differences: &[f32],
    ) -> Vec<[f32; 2]> {
        let size = (width, height);
        let region = MTLRegion::new_2d(0, 0, width as NSUInteger, height as NSUInteger);
        let from = texture(device, MTLPixelFormat::R32Float, size);
        from.replace_region(
            region,
            0,
            differences.as_ptr().cast(),
            (width * 4) as NSUInteger,
        );
        let across = texture(device, MTLPixelFormat::R32Float, size);
        let blurred = texture(device, MTLPixelFormat::R16Float, size);
        let out = texture(device, MTLPixelFormat::RGBA32Float, size);
        let sampler = SamplerDescriptor::new();
        sampler.set_min_filter(MTLSamplerMinMagFilter::Linear);
        sampler.set_mag_filter(MTLSamplerMinMagFilter::Linear);
        sampler.set_address_mode_s(MTLSamplerAddressMode::ClampToEdge);
        sampler.set_address_mode_t(MTLSamplerAddressMode::ClampToEdge);
        sampler.set_normalized_coordinates(true);
        let sampler = device.new_sampler(&sampler);
        let queue = device.new_command_queue();
        let commands = queue.new_command_buffer();
        let grid = MTLSize::new(width as NSUInteger, height as NSUInteger, 1);
        let one = MTLSize::new(1, 1, 1);
        for (down, from, to) in [(0u32, &from, &across), (1, &across, &blurred)] {
            let encoder = commands.new_compute_command_encoder();
            encoder.set_compute_pipeline_state(blur);
            encoder.set_texture(0, Some(from));
            encoder.set_texture(1, Some(to));
            let down = [down; 4];
            encoder.set_bytes(0, 16, down.as_ptr().cast());
            encoder.dispatch_thread_groups(grid, one);
            encoder.end_encoding();
        }
        let encoder = commands.new_compute_command_encoder();
        encoder.set_compute_pipeline_state(detail_at);
        encoder.set_texture(0, Some(&blurred));
        encoder.set_texture(2, Some(&out));
        encoder.set_sampler_state(0, Some(&sampler));
        encoder.dispatch_thread_groups(grid, one);
        encoder.end_encoding();
        commands.commit();
        commands.wait_until_completed();
        let mut read = vec![[0.0f32; 4]; width * height];
        out.get_bytes(
            read.as_mut_ptr().cast(),
            (width * 16) as NSUInteger,
            region,
            0,
        );
        read.iter().map(|&[b, k, ..]| [b, k]).collect()
    }

    /// WGSL's prelude and its detail kernels in Metal's words, and the
    /// kernels' names there: its blur's, then its read back's.
    pub(super) fn wgsl_as_metal() -> (String, [String; 2]) {
        use naga::back::msl;
        let source = wgsl(WGSL_DETAIL_KERNEL);
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        let target = |binding: u32| match binding {
            0 => msl::BindTarget {
                texture: Some(0),
                ..Default::default()
            },
            1 => msl::BindTarget {
                texture: Some(1),
                mutable: true,
                ..Default::default()
            },
            2 => msl::BindTarget {
                buffer: Some(0),
                ..Default::default()
            },
            3 => msl::BindTarget {
                sampler: Some(msl::BindSamplerTarget::Resource(0)),
                ..Default::default()
            },
            _ => msl::BindTarget {
                texture: Some(2),
                mutable: true,
                ..Default::default()
            },
        };
        let resources: std::collections::BTreeMap<_, _> = (0..5)
            .map(|binding| (naga::ResourceBinding { group: 0, binding }, target(binding)))
            .collect();
        let per_entry_point_map = (module.entry_points.iter())
            .map(|entry| {
                let resources = msl::EntryPointResources {
                    resources: resources.clone(),
                    ..Default::default()
                };
                (entry.name.clone(), resources)
            })
            .collect();
        let options = msl::Options {
            lang_version: (2, 4),
            per_entry_point_map,
            fake_missing_bindings: false,
            ..Default::default()
        };
        let (source, translation) =
            msl::write_string(&module, &info, &options, &msl::PipelineOptions::default())
                .expect("WGSL as Metal");
        let name = |entry: &str| {
            let at = (module.entry_points.iter())
                .position(|e| e.name == entry)
                .expect("the kernel");
            translation.entry_point_names[at].clone().expect("its name")
        };
        (source, [name("shot_detail_blur"), name("detail_at")])
    }
}

#[cfg(target_os = "macos")]
#[test]
fn both_preludes_blur_tone_detail_and_read_it_back_as_the_crate_does() {
    let Some(device) = gpu::device() else { return };
    let (width, height) = (23, 9);
    let differences = differences(width, height);
    let mut cpu = crate::detail::Detail::default();
    cpu.ready(width, height, crate::WHOLE_PICTURE, |y, row| {
        row.copy_from_slice(&differences[y * width..][..width]);
    });
    let (wgsl, names) = detail_gpu::wgsl_as_metal();
    for (language, source, names) in [
        (
            "Metal",
            metal(METAL_DETAIL_KERNEL),
            ["shot_detail_blur", "detail_at"],
        ),
        ("WGSL", wgsl, [&names[0], &names[1]].map(String::as_str)),
    ] {
        let kernels = detail_gpu::kernels(&device, &source, names);
        let gpu = detail_gpu::detail(&device, &kernels, (width, height), &differences);
        let mut kept_some = (false, false);
        for y in 0..height {
            let rows = cpu.rows(y).expect("a row");
            for x in 0..width {
                let [blurred, kept] = rows.at(x);
                let [gpu_blurred, gpu_kept] = gpu[y * width + x];
                // The blur in half floats, as a renderer keeps it: within
                // a part in 2,000 of the most it is, about 1, and the edge
                // mask within four times that.
                assert!(
                    (gpu_blurred - blurred).abs() < 6e-4 && (gpu_kept - kept).abs() < 2.4e-3,
                    "{language} ({x}, {y}): {:?} for {:?}",
                    [gpu_blurred, gpu_kept],
                    [blurred, kept],
                );
                kept_some.0 |= kept > 0.9;
                kept_some.1 |= kept < 0.5;
            }
        }
        assert_eq!(kept_some, (true, true), "flat and edges both");
    }
}
