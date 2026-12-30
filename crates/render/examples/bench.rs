//! Measures the cost of one frame on the CPU and the GPU for reproducible pointer paths.
//! Run with `cargo run --release -p glint-render --example bench [-- software|economical]`.

use glint_core::config::{Antialiasing, Motion};
use glint_core::designs::DESIGNS;
use glint_core::motion::{Trail, TrailParams};
use glint_core::CursorRole;
use glint_render::{Adapter, Gpu, Renderer, Scene, Sprite};
use std::time::Instant;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;

const FRAMES: usize = 2000;

fn main() -> windows::core::Result<()> {
    let adapter = match std::env::args().nth(1).as_deref() {
        Some("software") => Adapter::Software,
        Some("economical") => Adapter::Economical,
        _ => Adapter::Display,
    };
    let gpu = Gpu::new(adapter)?;
    println!("{}\n", gpu.adapter_name());
    let mut renderer = Renderer::new(&gpu)?;
    let default = Motion::default();
    let extreme = Motion {
        length: 1200.0,
        persistence_ms: 600.0,
        antialiasing: Antialiasing::High,
        intensity: 1.0,
        ..Motion::default()
    };
    println!(
        "{:<34}{:>12}{:>12}{:>12}{:>12}",
        "scenario", "cpu avg us", "cpu p99 us", "gpu avg us", "stamps"
    );
    for (name, motion, size, speed, hz) in [
        ("default, 1500 px/s, 144 Hz", &default, 32, 1500.0, 144.0),
        ("default, 6000 px/s, 144 Hz", &default, 32, 6000.0, 144.0),
        ("default, 6000 px/s, 360 Hz", &default, 32, 6000.0, 360.0),
        ("default, 200% scaling, 144 Hz", &default, 64, 8000.0, 144.0),
        ("maximum settings, 200%, 144 Hz", &extreme, 64, 12000.0, 144.0),
    ] {
        let sprite = Sprite::new(&gpu, &DESIGNS[0].render(CursorRole::Arrow, size, [0; 3], 0))?;
        let params = TrailParams::new(motion, 1.0, size as f32 / 32.0, sprite.visible_width);
        let target = gpu.target(3072, 3072, DXGI_FORMAT_B8G8R8A8_UNORM)?;
        let frame = 1.0 / hz;
        let (mut trail, mut stamps, mut times, mut count) = (Trail::default(), Vec::new(), Vec::new(), 0);
        let radius = 700.0;
        let run = |trail: &mut Trail, stamps: &mut Vec<_>, renderer: &mut Renderer, i: usize| {
            // A circle keeps the speed constant and bends the trail.
            let t = i as f64 * frame;
            let angle = (t * speed / radius) as f32;
            trail.push(1500.0 + radius as f32 * angle.cos(), 1500.0 + radius as f32 * angle.sin(), t, frame);
            trail.prune(t, params.persistence);
            trail.stamps(t, frame, &params, stamps);
            let scene = Scene { sprite: Some(&sprite), stamps, opacity: 0.6, ..Default::default() };
            let bounds = scene.bounds();
            if !bounds.is_empty() {
                let size = (bounds.width(), bounds.height());
                renderer.render(&gpu, &target.rtv, (0, 0), size, bounds, &scene).unwrap();
            }
        };
        for i in 0..200 {
            run(&mut trail, &mut stamps, &mut renderer, i);
        }
        for i in 200..200 + FRAMES {
            let start = Instant::now();
            run(&mut trail, &mut stamps, &mut renderer, i);
            unsafe { gpu.context.Flush() };
            times.push(start.elapsed().as_secs_f64() * 1e6);
            count += stamps.len();
            if i % 16 == 0 {
                // Keeps the queue short, as presenting does in the real program.
                wait(&gpu)?;
            }
        }
        wait(&gpu)?;
        // The counters are unreliable while the GPU changes its clock, so there are several tries.
        let (batch, mut samples) = (40, Vec::new());
        for round in 0..12 {
            let first = 200 + FRAMES + round * batch;
            let time = timed(&gpu, || {
                (first..first + batch).for_each(|i| run(&mut trail, &mut stamps, &mut renderer, i));
            })?;
            samples.extend(time.map(|t| t / batch as f64 * 1e6));
        }
        samples.sort_by(f64::total_cmp);
        let gpu_time = samples.get(samples.len() / 2).map_or("n/a".into(), |t| format!("{t:.1}"));
        times.sort_by(f64::total_cmp);
        println!(
            "{name:<34}{:>12.1}{:>12.1}{:>12}{:>12}",
            times.iter().sum::<f64>() / FRAMES as f64,
            times[FRAMES * 99 / 100],
            gpu_time,
            count / FRAMES
        );
    }
    Ok(())
}

fn query(gpu: &Gpu, kind: D3D11_QUERY) -> windows::core::Result<ID3D11Query> {
    let mut query = None;
    unsafe { gpu.device.CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, Some(&mut query))? };
    Ok(query.expect("set on success"))
}

/// Reads a query once the GPU has finished it.
fn result<T: Default>(gpu: &Gpu, query: &ID3D11Query) -> windows::core::Result<T> {
    let mut value = T::default();
    let start = Instant::now();
    while start.elapsed().as_secs() < 3 {
        let target = Some(&mut value as *mut T as *mut _);
        unsafe { gpu.context.GetData(query, target, size_of::<T>() as u32, 0)? };
        // Pending queries leave the value untouched, and none of the values used here are zero.
        let bytes = unsafe { std::slice::from_raw_parts(&value as *const T as *const u8, size_of::<T>()) };
        if bytes.iter().any(|&b| b != 0) {
            return Ok(value);
        }
        std::thread::yield_now();
    }
    panic!("the GPU did not answer");
}

fn wait(gpu: &Gpu) -> windows::core::Result<()> {
    let event = query(gpu, D3D11_QUERY_EVENT)?;
    unsafe { gpu.context.End(&event) };
    result::<u32>(gpu, &event).map(drop)
}

/// GPU seconds spent on the commands issued by `work`.
fn timed(gpu: &Gpu, work: impl FnOnce()) -> windows::core::Result<Option<f64>> {
    let disjoint = query(gpu, D3D11_QUERY_TIMESTAMP_DISJOINT)?;
    let (start, end) = (query(gpu, D3D11_QUERY_TIMESTAMP)?, query(gpu, D3D11_QUERY_TIMESTAMP)?);
    unsafe {
        gpu.context.Begin(&disjoint);
        gpu.context.End(&start);
        work();
        gpu.context.End(&end);
        gpu.context.End(&disjoint);
    }
    wait(gpu)?;
    let clock: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = result(gpu, &disjoint)?;
    let (a, b): (u64, u64) = (result(gpu, &start)?, result(gpu, &end)?);
    let valid = !clock.Disjoint.as_bool() && b > a;
    Ok(valid.then(|| (b - a) as f64 / clock.Frequency as f64))
}
