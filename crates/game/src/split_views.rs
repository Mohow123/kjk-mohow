//! The views of several players on one machine (splitscreen), and the
//! splitscreen performance test.
//!
//! Each player here has a view of the world in their own part of the
//! window: two players one above the other or side by side (`SIDE_BY_SIDE`),
//! three and four in a quarter each. The first player's view is the scene's
//! own camera. Each further player's is a copy of it that stands where that
//! player's camera stands (`play_view::further`). Every camera draws into an
//! image the size of its part, and so do the HUD and the menus of the player
//! it belongs to (`PlayerScreen`), so nothing of one player reaches into
//! another's part. A last camera puts the images on the window, with a thin
//! black line between them (`gap`). While one view fills the window (`whole`:
//! a conversation, a movie, a loading screen) there are no copies, and the
//! scene's camera draws to the window as it does for one player.
//!
//! The performance test (`KJK_SPLIT_VIEWS`, `kjk bench --split`) draws the
//! scene from two or four cameras at once, to measure what a second view of
//! the world takes. It adds no player. The scene's own camera draws into an
//! image that covers one half or one quarter of the screen. Each other camera
//! is a copy of it that
//! stands in the same place, looks another way and draws into an image of
//! its own. A last camera then puts the images side by side on the screen,
//! and the HUD and the menus draw over them as usual.
//!
//! Three savings work out what to draw from one camera only: the rooms'
//! occlusion queries (`room_queries`), the tiles of the combat lights
//! (`lights`) and the culling of objects in hidden rooms (`entity_cull` in
//! the rendering hub). They are off in splitscreen and in every run of the
//! test. A run with
//! `KJK_SPLIT_VIEWS=1` draws one view with the three off, and is the run
//! the others are compared with.
//!
//! The particles still face the scene's own camera, and the markers over
//! characters are placed as if it filled the screen. Both look wrong in a
//! split run. DLSS and FSR keep one history for all cameras, so the test
//! does not start with either, and splitscreen draws without them.

use std::collections::BTreeSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use bevy::asset::uuid_handle;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::camera::{
    CameraMainTextureUsages, CameraUpdateSystems, Hdr, ImageRenderTarget, RenderTarget,
};
use bevy::ecs::component::ComponentId;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, SpecializedMeshPipelineError, TextureFormat,
};
use bevy::render::view::NoIndirectDrawing;
use bevy::shader::ShaderRef;
use bevy::transform::TransformSystems;

use crate::lifecycle_view::OverlayCamera;
use crate::passes::RtGiEnabled;
use crate::scene::{FlyCamera, encoded_view};
use crate::shader_checks::load_internal_asset;
use crate::ui_composite::UiComposite;
use crate::video_effect::VideoGrade;

const SHADER: Handle<Shader> = uuid_handle!("5b0c7f0e-6a55-4a0e-9d55-2f6f3c1f9a47");

/// The render layer of the quads that show the images.
const LAYER: usize = crate::gui_scene::END_LAYER;

/// The order of the camera that puts the images on the screen. In the test
/// it draws after the views and before the first overlay (`fade_view`, at
/// 5). In splitscreen it draws after the HUD and the menus too, which are
/// in the images (`PlayerScreen`, at 13 the last).
const TEST_ORDER: isize = 4;
const SCREEN_ORDER: isize = 14;

/// On a camera that draws over the first player's view: the HUD, the menus,
/// a fade or a loading screen. While the window is split it draws into the
/// same image as that view. Its picture then has the size of that player's
/// part, and the HUD and the menus are laid out in it as they are in a window
/// of that size. Once one view fills the window again, it draws to the window.
#[derive(Component)]
pub(crate) struct PlayerScreen;

/// The image that the first player's view, HUD and menus draw to while the
/// window is split.
#[derive(Resource, Default)]
pub(crate) struct FirstImage(pub(crate) Option<AssetId<Image>>);

/// How many frames the copies take every component of the scene's camera
/// after a setting changed. The systems that bring a setting to the camera
/// do it in the same frame or the next (`temporal`, `scene_camera`).
const COPIED_FRAMES: u32 = 3;

/// How many frames the world is drawn as usual before the views split, so
/// that the HUD and the menus have taken the screen as their target.
const SETTLE_FRAMES: u32 = 30;

/// How many players there are on this machine (`set_players`).
static PLAYERS: AtomicU32 = AtomicU32::new(1);

/// How many views are drawn now: 1 while one fills the window.
static DRAWN: AtomicU32 = AtomicU32::new(1);

/// Whether two players' views are side by side now.
static BESIDE: AtomicBool = AtomicBool::new(false);

pub use ui::screens::options::{SPLIT_SIDE_BY_SIDE as SIDE_BY_SIDE, SPLIT_SWAPPED as SWAPPED};

/// The thickness of the line between two players' views on a window 1080
/// pixels high. It is a plain black line, as thin as that of Halo Infinite's
/// splitscreen, and grows with the window's height.
const LINE: f32 = 2.0;

/// The angle from the bottom to the top of a view half as high as the
/// window, in degrees, where a view as high as the window has `WHOLE_FOV`.
/// A half is twice as wide for its height, so that the same angle would
/// stretch its sides.
/// A view beside another is narrower than it is high, and has a larger
/// angle (`BESIDE_FOV`) so that its player still sees to the sides.
const HALF_FOV: f32 = 45.0;
const BESIDE_FOV: f32 = 80.0;
const WHOLE_FOV: f32 = 65.0;

/// This many players play on this machine, each with a view of their own.
/// Called before the game starts.
pub fn set_players(players: usize) {
    PLAYERS.store(players.max(1) as u32, Ordering::Relaxed);
}

/// How many players play on this machine. 1 in the performance test, which
/// adds views and no players.
pub(crate) fn players() -> usize {
    if test().is_some() {
        return 1;
    }
    PLAYERS.load(Ordering::Relaxed) as usize
}

/// The number of views of the performance test, when it is on.
fn test() -> Option<u32> {
    static ASKED: OnceLock<Option<u32>> = OnceLock::new();
    *ASKED.get_or_init(|| views_of(std::env::var("KJK_SPLIT_VIEWS").ok()?.as_str()))
}

/// How many views the window may show: the test's 1, 2 or 4, else one for
/// each player here. None with one player and no test.
pub fn asked() -> Option<u32> {
    test().or_else(|| {
        let players = PLAYERS.load(Ordering::Relaxed);
        (players > 1).then_some(players)
    })
}

/// How many times as high as a player's part of the window the whole window
/// is, while it is split between players. None while one view fills it.
pub fn parts_high() -> Option<f32> {
    let views = DRAWN.load(Ordering::Relaxed);
    let split = test().is_none() && views > 1;
    split.then(|| grid(views, BESIDE.load(Ordering::Relaxed)).y as f32)
}

/// The angle from the bottom to the top of a player's view, in degrees, of
/// a camera that has `fov` when it fills the window. One view above another
/// narrows it, and one beside another widens it, zoomed in or not
/// (`HALF_FOV`, `BESIDE_FOV`). Quarters have the
/// window's own shape and keep it.
pub(crate) fn split_fov(fov: f32) -> f32 {
    if test().is_some() {
        return fov;
    }
    let (views, beside) = (
        DRAWN.load(Ordering::Relaxed),
        BESIDE.load(Ordering::Relaxed),
    );
    fov_of(fov, views, beside)
}

/// `split_fov` with `views` drawn, two of them `beside` each other or not.
fn fov_of(fov: f32, views: u32, beside: bool) -> f32 {
    if views != 2 {
        return fov;
    }
    let tangent = |degrees: f32| (degrees.to_radians() / 2.0).tan();
    let split = if beside { BESIDE_FOV } else { HALF_FOV };
    let scaled = tangent(fov) * tangent(split) / tangent(WHOLE_FOV);
    (2.0 * scaled.atan()).to_degrees()
}

fn views_of(text: &str) -> Option<u32> {
    match text.trim() {
        "1" => Some(1),
        "2" => Some(2),
        "4" => Some(4),
        _ => None,
    }
}

/// How far each view is turned from the one before it, in degrees
/// (`KJK_SPLIT_TURN`). Without it the views look evenly around. At 0 every
/// view shows the same picture.
fn turn(views: u32) -> f32 {
    std::env::var("KJK_SPLIT_TURN")
        .ok()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|degrees| degrees.is_finite())
        .unwrap_or(360.0 / views as f32)
}

/// How many views stand beside each other and above each other.
fn grid(views: u32, beside: bool) -> UVec2 {
    if views > 2 {
        UVec2::new(2, 2)
    } else if beside && views == 2 {
        UVec2::new(2, 1)
    } else {
        UVec2::new(1, views)
    }
}

/// The line between two players' views on a screen of `screen` pixels: an
/// even number of pixels, so that it takes as many from each. None in the
/// test.
fn gap(screen: UVec2) -> u32 {
    if test().is_some() {
        return 0;
    }
    2 * ((LINE / 2.0 * screen.y as f32 / 1080.0).round() as u32).max(1)
}

/// The size of each view on a screen of `screen` pixels, with lines `gap`
/// pixels thick between them.
fn view_size(screen: UVec2, grid: UVec2, gap: u32) -> UVec2 {
    (screen.saturating_sub((grid - UVec2::ONE) * gap) / grid).max(UVec2::ONE)
}

/// Which part of the screen view `index` of `views` has, 0 for the top left
/// one. Two players can change places (`SWAPPED`).
fn part(index: u32, views: u32, swapped: bool) -> u32 {
    match swapped && views == 2 {
        true => 1 - index,
        false => index,
    }
}

/// The middle and the half size of the screen's part `index` in clip space.
/// Part 0 is at the top left.
fn place(index: u32, grid: UVec2, screen: UVec2, gap: u32) -> Vec4 {
    let line = gap as f32 / screen.max(UVec2::ONE).as_vec2();
    let half = (Vec2::ONE - line * (grid - UVec2::ONE).as_vec2()) / grid.as_vec2();
    let column = (index % grid.x) as f32;
    let row = (index / grid.x) as f32;
    Vec4::new(
        -1.0 + half.x * (2.0 * column + 1.0) + 2.0 * line.x * column,
        1.0 - half.y * (2.0 * row + 1.0) - 2.0 * line.y * row,
        half.x,
        half.y,
    )
}

pub struct SplitViewsPlugin;

impl Plugin for SplitViewsPlugin {
    fn build(&self, app: &mut App) {
        let Some(views) = asked() else {
            if let Ok(text) = std::env::var("KJK_SPLIT_VIEWS") {
                warn!("KJK_SPLIT_VIEWS={text}: the test draws 1, 2 or 4 views, so it is off");
            }
            return;
        };
        app.insert_resource(Split {
            views,
            turn: turn(views),
            waited: 0,
            drawn: None,
            refused: false,
            copying: 0,
        })
        .init_resource::<FirstImage>()
        // A camera given another target takes its size the same frame
        // (`aim`).
        .add_systems(PostUpdate, split.before(CameraUpdateSystems))
        .add_systems(Last, publish);
        if views == 1 {
            return;
        }
        crate::tone::load(app);
        load_internal_asset!(app, SHADER, "split_view.wesl", crate::shader_checks::wesl);
        app.add_plugins(MaterialPlugin::<SplitViewMaterial>::default())
            .add_systems(
                PostUpdate,
                follow
                    .after(TransformSystems::Propagate)
                    .after(CameraUpdateSystems)
                    .before(VisibilitySystems::UpdateFrusta),
            );
    }
}

#[derive(Resource)]
struct Split {
    views: u32,
    turn: f32,
    waited: u32,
    drawn: Option<Drawn>,
    /// The run upscales with DLSS or FSR, so the test did not start.
    refused: bool,
    /// For how many more frames the copies take every component of the
    /// scene's camera (`COPIED_FRAMES`).
    copying: u32,
}

struct Drawn {
    /// The scene's own camera, which draws view 0.
    main: Entity,
    /// The copies, which draw the views after it.
    copies: Vec<Entity>,
    /// The camera that puts the images on the screen.
    screen: Entity,
    quads: Vec<Entity>,
    images: Vec<Handle<Image>>,
    places: Vec<Handle<SplitViewMaterial>>,
    size: UVec2,
    grid: UVec2,
    /// Two players' views have changed places (`SWAPPED`).
    swapped: bool,
    /// What the scene's camera drew to before.
    target: RenderTarget,
    /// The components the scene's camera had when it was last copied.
    components: BTreeSet<ComponentId>,
    /// The scene camera's components that its copies do not have.
    missing: Vec<String>,
}

/// On each copy of the scene's camera: its view's number, from 1.
#[derive(Component)]
pub(crate) struct SplitView(u32);

/// Shows one view's image in its part of the screen.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
struct SplitViewMaterial {
    #[uniform(0)]
    place: Vec4,
    #[texture(1)]
    #[sampler(2)]
    image: Handle<Image>,
}

impl Material for SplitViewMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// Splits the view once the world has been drawn for a while, and keeps the
/// copies' components those of the scene's camera.
fn split(world: &mut World) {
    world.resource_scope(|world, mut split: Mut<Split>| {
        if split.views == 1 {
            return;
        }
        let main = world
            .query_filtered::<Entity, (With<FlyCamera>, With<Camera3d>)>()
            .single(world)
            .ok();
        if split
            .drawn
            .as_ref()
            .is_some_and(|drawn| main != Some(drawn.main))
        {
            if let Some(drawn) = split.drawn.take() {
                end(world, &drawn);
            }
            split.waited = 0;
        }
        let Some(main) = main else { return };
        if test().is_none() {
            show_heads(world, main, &split);
        }
        if test().is_none() && whole(world) {
            if let Some(drawn) = split.drawn.take() {
                join(world, main, &drawn);
            }
            return;
        }
        let on = |key: &str| {
            test().is_none()
                && world
                    .get_resource::<crate::settings::Settings>()
                    .is_some_and(|settings| settings.on(key))
        };
        let (beside, swapped) = (on(SIDE_BY_SIDE), on(SWAPPED));
        BESIDE.store(beside, Ordering::Relaxed);
        let grid = grid(split.views, beside);
        // The players changed how the window is split.
        if (split.drawn.as_ref())
            .is_some_and(|drawn| (drawn.grid, drawn.swapped) != (grid, swapped))
            && let Some(drawn) = split.drawn.take()
        {
            join(world, main, &drawn);
        }
        if world.is_resource_changed::<crate::settings::Settings>()
            || world.is_resource_changed::<crate::temporal::Temporal>()
        {
            split.copying = COPIED_FRAMES;
        }
        let all = split.copying > 0;
        split.copying = split.copying.saturating_sub(1);
        if let Some(drawn) = split.drawn.as_mut() {
            resize(world, drawn, grid);
            copy_components(world, drawn, all);
            if test().is_none() {
                let scale = world
                    .get::<Camera>(drawn.screen)
                    .and_then(Camera::target_scaling_factor);
                aim_screens(world, &image_target(&drawn.images[0], scale));
            }
            return;
        }
        let loading = world
            .get_resource::<crate::sim_host::Loading>()
            .is_some_and(|loading| loading.active);
        if loading {
            split.waited = 0;
            return;
        }
        split.waited += 1;
        let settled = test().is_none() || split.waited > SETTLE_FRAMES;
        if !settled || split.refused {
            return;
        }
        if vendor_upscaler(world) {
            // With several players here the game uses its own upscaler in
            // place of either (`temporal::choose`), from the next frame on.
            if test().is_some() {
                warn!("the splitscreen test does not run with DLSS or FSR");
                split.refused = true;
            }
            return;
        }
        split.drawn = begin(world, main, split.views, (grid, swapped));
        if let Some(drawn) = &split.drawn {
            let first = drawn.images[0].id();
            world.insert_resource(FirstImage(Some(first)));
            DRAWN.store(split.views, Ordering::Relaxed);
        }
    });
}

/// Each player's camera draws the heads of the characters that the other
/// players here look through, and leaves out their own
/// (`first_person::camera_layers`). The scene's camera is left as it is
/// while a loading screen holds it back.
fn show_heads(world: &mut World, main: Entity, split: &Split) {
    if world.entity(main).contains::<crate::lifecycle_view::Held>() {
        return;
    }
    let copies = split.drawn.iter().flat_map(|drawn| &drawn.copies);
    let cameras: Vec<Entity> = std::iter::once(main).chain(copies.copied()).collect();
    for (at, camera) in cameras.into_iter().enumerate() {
        let layers = crate::first_person::camera_layers(at, split.views as usize);
        let mut camera = world.entity_mut(camera);
        if camera.get::<RenderLayers>() != Some(&layers) {
            camera.insert(layers);
        }
    }
}

/// One view fills the window again: the scene's camera, the HUD and the
/// menus draw to it as they do for one player.
fn join(world: &mut World, main: Entity, drawn: &Drawn) {
    aim(world, main, &drawn.target);
    aim_screens(world, &drawn.target);
    end(world, drawn);
    DRAWN.store(1, Ordering::Relaxed);
}

/// A camera's target that is `image`, which has as many pixels to a logical
/// pixel as the window (`scale`). The pointer's place, which the menus read
/// in the window's logical pixels, then fits what they draw.
fn image_target(image: &Handle<Image>, scale: Option<f32>) -> RenderTarget {
    RenderTarget::Image(ImageRenderTarget {
        handle: image.clone(),
        scale_factor: scale.unwrap_or(1.0),
    })
}

/// The first player's HUD and menus draw to `target`.
fn aim_screens(world: &mut World, target: &RenderTarget) {
    let image = |target: &RenderTarget| match target {
        RenderTarget::Image(image) => Some((image.handle.id(), image.scale_factor.to_bits())),
        _ => None,
    };
    let screens: Vec<Entity> = world
        .query_filtered::<(Entity, &RenderTarget), With<PlayerScreen>>()
        .iter(world)
        .filter(|(_, at)| image(at) != image(target))
        .map(|(entity, _)| entity)
        .collect();
    for screen in screens {
        aim(world, screen, target);
    }
}

/// `camera` draws to `target` from now on. Bevy reads the size of a target
/// again only when the camera's lens or the target's own size changes, so
/// the lens is marked as changed.
fn aim(world: &mut World, camera: Entity, target: &RenderTarget) {
    let mut camera = world.entity_mut(camera);
    camera.insert(target.clone());
    if let Some(mut lens) = camera.get_mut::<Projection>() {
        lens.set_changed();
    }
}

/// Whether one view fills the window for every player here: a conversation,
/// a movie, a script's fade, photo mode, a swoop race, a turret or a loading
/// screen has it, or no game is played.
fn whole(world: &World) -> bool {
    use crate::play_view::further::FurtherSeats;
    let Some(presented) = world.get_resource::<crate::sim_host::PresentedSnapshot>() else {
        return true;
    };
    let now = presented.0.current();
    let own = world.get_resource::<crate::sim_host::OwnSeat>();
    let further = world.get_resource::<FurtherSeats>();
    let seats = (own.map(|own| own.0).into_iter()).chain(
        further
            .iter()
            .flat_map(|seats| seats.0.iter().copied().flatten()),
    );
    let movie = world.get_resource::<crate::movie_view::Showing>();
    let loading = world.get_resource::<crate::sim_host::Loading>();
    let photo = world.get_resource::<crate::photo_mode::PhotoMode>();
    further.is_none()
        || crate::fade_view::covered(&presented.0) > 0.0
        || photo.is_some_and(|photo| photo.is_on())
        || now.minigame.is_some()
        || movie.is_some_and(|movie| movie.0)
        || loading.is_some_and(|loading| loading.active)
        || seats.into_iter().any(|seat| now.talk_for(seat).is_some())
}

fn vendor_upscaler(world: &World) -> bool {
    use crate::temporal::{Antialias, Temporal, Upscaler};
    world.get_resource::<Temporal>().is_some_and(|temporal| {
        temporal.fsr_starting.is_some()
            || matches!(
                temporal.used,
                Antialias::Upscale(Upscaler::Dlss | Upscaler::Fsr, _)
            )
    })
}

/// Makes the images, the copies and the camera that shows them.
fn begin(
    world: &mut World,
    main: Entity,
    views: u32,
    (grid, swapped): (UVec2, bool),
) -> Option<Drawn> {
    let camera = world.entity(main);
    let lens = camera.get::<Camera>()?;
    let (whole, scale) = (lens.physical_target_size()?, lens.target_scaling_factor());
    let gap = gap(whole);
    let size = view_size(whole, grid, gap);
    let target = camera.get::<RenderTarget>()?.clone();
    let msaa = camera.get::<Msaa>().copied().unwrap_or_default();
    let usages = *camera.get::<CameraMainTextureUsages>()?;
    let hdr = camera.contains::<Hdr>();

    let images: Vec<Handle<Image>> = (0..views)
        .map(|_| {
            world
                .resource_mut::<Assets<Image>>()
                .add(Image::new_target_texture(
                    size.x,
                    size.y,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ))
        })
        .collect();

    let mut screen = world.spawn((
        Camera3d::default(),
        Camera {
            order: if test().is_some() {
                TEST_ORDER
            } else {
                SCREEN_ORDER
            },
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection::default_3d()),
        encoded_view(),
        RenderLayers::layer(LAYER),
        OverlayCamera,
        // The HUD draws on top of this camera's texture only while both
        // ask for the same one.
        (target.clone(), msaa, usages),
    ));
    if hdr {
        screen.insert(Hdr);
    }
    let screen = screen.id();

    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(2.0, 2.0));
    let parts: Vec<(Vec4, Handle<Image>)> = (0..views)
        .map(|index| place(part(index, views, swapped), grid, whole, gap))
        .zip(images.iter().cloned())
        .collect();
    let mut places = Vec::new();
    let quads = parts
        .into_iter()
        .map(|(part, image)| {
            let material = world
                .resource_mut::<Assets<SplitViewMaterial>>()
                .add(SplitViewMaterial { place: part, image });
            places.push(material.clone());
            world
                .spawn((
                    Mesh3d(quad.clone()),
                    MeshMaterial3d(material),
                    RenderLayers::layer(LAYER),
                    NoFrustumCulling,
                ))
                .id()
        })
        .collect();

    let copies = (1..views).map(|index| world.spawn(SplitView(index)).id());
    let copies = copies.collect();
    aim(world, main, &image_target(&images[0], scale));
    let mut drawn = Drawn {
        main,
        copies,
        screen,
        quads,
        images,
        places,
        size,
        grid,
        swapped,
        target,
        components: BTreeSet::new(),
        missing: Vec::new(),
    };
    copy_components(world, &mut drawn, true);
    info!(
        views,
        width = size.x,
        height = size.y,
        "the window is split"
    );
    Some(drawn)
}

/// The scene's camera is gone, so its copies, the images' camera and the
/// quads go too.
fn end(world: &mut World, drawn: &Drawn) {
    world.insert_resource(FirstImage(None));
    for &entity in drawn
        .copies
        .iter()
        .chain(&drawn.quads)
        .chain([&drawn.screen])
    {
        world.despawn(entity);
    }
}

/// Gives the images the size of their part of the screen again after the
/// screen changed its own.
fn resize(world: &mut World, drawn: &mut Drawn, grid: UVec2) {
    let Some(whole) = world
        .get::<Camera>(drawn.screen)
        .and_then(Camera::physical_target_size)
    else {
        return;
    };
    let gap = gap(whole);
    let size = view_size(whole, grid, gap);
    if size == drawn.size {
        return;
    }
    drawn.size = size;
    let mut materials = world.resource_mut::<Assets<SplitViewMaterial>>();
    let views = drawn.images.len() as u32;
    let swapped = drawn.swapped;
    let parts = (0..views).map(|index| place(part(index, views, swapped), grid, whole, gap));
    for (part, material) in parts.zip(&drawn.places) {
        if let Some(mut material) = materials.get_mut(material) {
            material.place = part;
        }
    }
    let mut images = world.resource_mut::<Assets<Image>>();
    for image in &drawn.images {
        if let Some(mut image) = images.get_mut(image) {
            image.resize(Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            });
        }
    }
}

/// Copies the scene camera's components to its copies, when it gained or
/// lost one since the last time. The settings and the scene add and remove
/// passes that way (`scene_camera`, `prepasses`). With `all` it copies them
/// also when only their values may have changed.
///
/// The copies do not take what belongs to the first player's view: that
/// player's HUD and menus (`UiComposite`) and the colours of a Force sight
/// (`VideoGrade`). The light probes are worked out once, for the scene's
/// camera (`RtGiEnabled`).
fn copy_components(world: &mut World, drawn: &mut Drawn, all: bool) {
    let of = |world: &World, entity: Entity| -> BTreeSet<ComponentId> {
        world
            .entity(entity)
            .archetype()
            .components()
            .iter()
            .copied()
            .collect()
    };
    let now = of(world, drawn.main);
    if now == drawn.components && !all {
        return;
    }
    let direct = world.register_component::<NoIndirectDrawing>();
    let own: BTreeSet<ComponentId> = [
        world.register_component::<SplitView>(),
        world.register_component::<OverlayCamera>(),
    ]
    .into();
    let not_copied: BTreeSet<ComponentId> = [
        world.register_component::<FlyCamera>(),
        world.register_component::<crate::room_queries::QueryView>(),
        world.register_component::<Children>(),
        world.register_component::<UiComposite>(),
        world.register_component::<VideoGrade>(),
        world.register_component::<RtGiEnabled>(),
    ]
    .into();
    for (&copy, image) in drawn.copies.iter().zip(&drawn.images[1..]) {
        world
            .entity_mut(drawn.main)
            .clone_with_opt_out(copy, |builder| {
                // Denying a component also denies those that require it, so
                // `RenderTarget`, which `Camera` requires, is copied and
                // then replaced below.
                builder.deny::<(FlyCamera, crate::room_queries::QueryView, Children)>();
            });
        world
            .entity_mut(copy)
            .insert((RenderTarget::Image(image.clone().into()), OverlayCamera))
            .remove::<(UiComposite, VideoGrade, RtGiEnabled)>();
        // Bevy's own marker cannot be cloned.
        if now.contains(&direct) {
            world.entity_mut(copy).insert(NoIndirectDrawing);
        }
        // Only what the scene's camera lost since the last copy. What Bevy
        // adds to a copy by itself stays.
        for &gone in drawn.components.difference(&now) {
            world.entity_mut(copy).remove_by_id(gone);
        }
    }
    drawn.missing = drawn.copies.first().map_or_else(Vec::new, |&copy| {
        let has = of(world, copy);
        now.difference(&has)
            .filter(|id| !not_copied.contains(id) && !own.contains(id))
            .filter_map(|&id| world.components().get_name(id))
            .map(|name| name.to_string())
            .collect()
    });
    if !drawn.missing.is_empty() {
        info!(
            "the splitscreen test's copies of the scene's camera lack: {}",
            drawn.missing.join(", ")
        );
    }
    drawn.components = now;
}

/// Places each copy where its player's camera stands, with the scene
/// camera's lens at that player's angle. In the test each stands where the
/// scene's camera does, turned about the upright axis.
#[allow(clippy::type_complexity)]
fn follow(
    split: Res<Split>,
    (shots, origin): (
        Option<Res<crate::play_view::further::FurtherShots>>,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    main: Query<(&Camera, &Transform, &Projection, &Msaa), (With<FlyCamera>, Without<SplitView>)>,
    mut copies: Query<(
        &SplitView,
        &mut Camera,
        &mut Transform,
        &mut GlobalTransform,
        &mut Projection,
        &mut Msaa,
    )>,
) {
    let Ok((camera, at, lens, samples)) = main.single() else {
        return;
    };
    for (view, mut copy, mut transform, mut global, mut projection, mut msaa) in &mut copies {
        *copy = Camera {
            // Each copy draws after the scene's camera and before the
            // camera that shows the images.
            order: view.0 as isize,
            ..camera.clone()
        };
        if test().is_none() {
            // A menu of the first player rests or moves that player's view
            // alone (`ui_view::rest_scene`, `ui_view::shift_scene`).
            copy.is_active = true;
            copy.sub_camera_view = None;
        }
        let turned = Quat::from_rotation_y((split.turn * view.0 as f32).to_radians());
        *transform = at.with_rotation(turned * at.rotation);
        *projection = lens.clone();
        if test().is_none() {
            let shot = (shots.as_deref())
                .and_then(|shots| shots.0.get(view.0 as usize - 1).copied().flatten());
            // A player with nobody to follow keeps the first player's view.
            if let Some(shot) = shot {
                *transform = crate::play_view::camera_at(shot.eye, shot.angles, origin.as_deref());
                if let Projection::Perspective(perspective) = &mut *projection {
                    perspective.fov = split_fov(shot.fov).to_radians();
                    perspective.near = shot.near;
                }
            } else {
                *transform = *at;
            }
        }
        *global = GlobalTransform::from(*transform);
        msaa.set_if_neq(*samples);
    }
}

/// What the test draws, for the dump. The bench reads it, so that a run
/// that did not split is not taken for one that did.
fn publish(
    split: Res<Split>,
    facts: Option<ResMut<console::DumpFacts>>,
    copies: Query<&Camera, With<SplitView>>,
) {
    let Some(mut facts) = facts.filter(|facts| facts.wanted()) else {
        return;
    };
    let drawn = split.drawn.as_ref();
    let views = 1 + copies.iter().filter(|copy| copy.is_active).count();
    facts.0.insert(
        "split_views".into(),
        serde_json::json!({
            "asked": split.views,
            "views": views,
            "size": drawn.map(|drawn| drawn.size.to_array()),
            "turn": split.turn,
            "upscaler": split.refused,
            "missing": drawn.map(|drawn| &drawn.missing),
        }),
    );
}

#[cfg(feature = "probes")]
#[path = "split_views_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::probes;
