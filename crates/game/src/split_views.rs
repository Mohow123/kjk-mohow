//! The splitscreen performance test (`KJK_SPLIT_VIEWS`, `kjk bench --split`).
//!
//! It draws the scene from two or four cameras at once, to measure what a
//! second view of the world takes before splitscreen is built. It adds no
//! player. The scene's own camera draws into an image that covers one half
//! or one quarter of the screen. Each other camera is a copy of it that
//! stands in the same place, looks another way and draws into an image of
//! its own. A last camera then puts the images side by side on the screen,
//! and the HUD and the menus draw over them as usual.
//!
//! Three savings work out what to draw from one camera only: the rooms'
//! occlusion queries (`room_queries`), the tiles of the combat lights
//! (`lights`) and the culling of objects in hidden rooms (`entity_cull` in
//! the rendering hub). They are off in every run of the test. A run with
//! `KJK_SPLIT_VIEWS=1` draws one view with the three off, and is the run
//! the others are compared with.
//!
//! The particles still face the scene's own camera, and the markers over
//! characters are placed as if it filled the screen. Both look wrong in a
//! split run. DLSS and FSR keep one history for all cameras, so the test
//! does not start with either.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use bevy::asset::uuid_handle;
use bevy::camera::visibility::{NoFrustumCulling, RenderLayers, VisibilitySystems};
use bevy::camera::{CameraMainTextureUsages, CameraUpdateSystems, Hdr, RenderTarget};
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
use crate::scene::{FlyCamera, encoded_view};
use crate::shader_checks::load_internal_asset;

const SHADER: Handle<Shader> = uuid_handle!("5b0c7f0e-6a55-4a0e-9d55-2f6f3c1f9a47");

/// The render layer of the quads that show the images.
const LAYER: usize = 13;

/// The order of the camera that puts the images on the screen. It draws
/// after the views and before the first overlay (`fade_view`, at 5).
const SCREEN_ORDER: isize = 4;

/// How many frames the world is drawn as usual before the views split, so
/// that the HUD and the menus have taken the screen as their target.
const SETTLE_FRAMES: u32 = 30;

/// How many views `KJK_SPLIT_VIEWS` asks for: 1, 2 or 4. None when the test
/// is off.
pub fn asked() -> Option<u32> {
    static ASKED: OnceLock<Option<u32>> = OnceLock::new();
    *ASKED.get_or_init(|| views_of(std::env::var("KJK_SPLIT_VIEWS").ok()?.as_str()))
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
fn grid(views: u32) -> UVec2 {
    if views == 4 {
        UVec2::new(2, 2)
    } else {
        UVec2::new(1, views)
    }
}

/// The size of each view on a screen of `screen` pixels.
fn view_size(screen: UVec2, grid: UVec2) -> UVec2 {
    (screen / grid).max(UVec2::ONE)
}

/// The middle and the half size of view `index` in clip space. View 0 is at
/// the top left.
fn place(index: u32, grid: UVec2) -> Vec4 {
    let half = Vec2::ONE / grid.as_vec2();
    let column = (index % grid.x) as f32;
    let row = (index / grid.x) as f32;
    Vec4::new(
        -1.0 + half.x * (2.0 * column + 1.0),
        1.0 - half.y * (2.0 * row + 1.0),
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
        })
        .add_systems(Last, (split, publish).chain());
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
    size: UVec2,
    /// The components the scene's camera had when it was last copied.
    components: BTreeSet<ComponentId>,
    /// The scene camera's components that its copies do not have.
    missing: Vec<String>,
}

/// On each copy of the scene's camera: its view's number, from 1.
#[derive(Component)]
struct SplitView(u32);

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
        let grid = grid(split.views);
        if let Some(drawn) = split.drawn.as_mut() {
            resize(world, drawn, grid);
            copy_components(world, drawn);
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
        if split.waited <= SETTLE_FRAMES || split.refused {
            return;
        }
        if vendor_upscaler(world) {
            warn!("the splitscreen test does not run with DLSS or FSR");
            split.refused = true;
            return;
        }
        split.drawn = begin(world, main, split.views);
    });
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
fn begin(world: &mut World, main: Entity, views: u32) -> Option<Drawn> {
    let grid = grid(views);
    let camera = world.entity(main);
    let size = view_size(camera.get::<Camera>()?.physical_target_size()?, grid);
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
            order: SCREEN_ORDER,
            clear_color: ClearColorConfig::Custom(Color::BLACK),
            ..default()
        },
        Projection::Orthographic(OrthographicProjection::default_3d()),
        encoded_view(),
        RenderLayers::layer(LAYER),
        OverlayCamera,
        // The HUD draws on top of this camera's texture only while both
        // ask for the same one.
        (target, msaa, usages),
    ));
    if hdr {
        screen.insert(Hdr);
    }
    let screen = screen.id();

    let quad = world
        .resource_mut::<Assets<Mesh>>()
        .add(Rectangle::new(2.0, 2.0));
    let quads = (0..views)
        .zip(&images)
        .map(|(index, image)| {
            let material =
                world
                    .resource_mut::<Assets<SplitViewMaterial>>()
                    .add(SplitViewMaterial {
                        place: place(index, grid),
                        image: image.clone(),
                    });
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
    world
        .entity_mut(main)
        .insert(RenderTarget::Image(images[0].clone().into()));
    let mut drawn = Drawn {
        main,
        copies,
        screen,
        quads,
        images,
        size,
        components: BTreeSet::new(),
        missing: Vec::new(),
    };
    copy_components(world, &mut drawn);
    info!(
        views,
        width = size.x,
        height = size.y,
        "the splitscreen test draws"
    );
    Some(drawn)
}

/// The scene's camera is gone, so its copies, the images' camera and the
/// quads go too.
fn end(world: &mut World, drawn: &Drawn) {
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
    let Some(size) = world
        .get::<Camera>(drawn.screen)
        .and_then(Camera::physical_target_size)
        .map(|screen| view_size(screen, grid))
    else {
        return;
    };
    if size == drawn.size {
        return;
    }
    drawn.size = size;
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
/// passes that way (`scene_camera`, `prepasses`).
fn copy_components(world: &mut World, drawn: &mut Drawn) {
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
    if now == drawn.components {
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
            .insert((RenderTarget::Image(image.clone().into()), OverlayCamera));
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

/// Places each copy where the scene's camera is, turned about the upright
/// axis, with its lens.
#[allow(clippy::type_complexity)]
fn follow(
    split: Res<Split>,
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
        let turned = Quat::from_rotation_y((split.turn * view.0 as f32).to_radians());
        *transform = at.with_rotation(turned * at.rotation);
        *global = GlobalTransform::from(*transform);
        *projection = lens.clone();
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
