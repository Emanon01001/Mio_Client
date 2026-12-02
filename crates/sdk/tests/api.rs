use mio_sdk::{
    bridge::{Bridge, Command, World},
    *,
};
use std::sync::atomic::{AtomicU64, Ordering};

fn player() -> Player {
    Player {
        position: Vec3::new(1., 64., 2.),
        eye_position: Vec3::new(1., 65.62, 2.),
        velocity: Vec3::new(3., 2., 4.),
        rotation: Rotation {
            yaw: 90.,
            pitch: 0.,
        },
    }
}
#[test]
fn state_units_and_view_convention() {
    let (game, backend) = Bridge::new();
    assert_eq!(game.player(), Err(Error::NoWorld));
    backend.publish(Some(World(10, 1)), Some(player()), true);
    let p = game.player().unwrap();
    assert!((p.horizontal_speed() - 5.).abs() < 1e-5);
    assert!((p.speed() - 29f32.sqrt()).abs() < 1e-6);
    assert!((p.direction().x + 1.).abs() < 1e-6);
    for yaw in [-179., -90., 0., 90., 179.] {
        for pitch in [-60., 0., 60.] {
            let r = Rotation { yaw, pitch };
            let back = Rotation::from_direction(r.direction()).unwrap();
            assert!((back.yaw - yaw).abs() < 1e-3);
            assert!((back.pitch - pitch).abs() < 1e-3);
        }
    }
    assert!(Vec3::default().normalized().is_none());
}
#[test]
fn queued_click_and_velocity_have_explicit_completion() {
    let (game, backend) = Bridge::new();
    backend.publish(Some(World(10, 1)), Some(player()), true);
    let click = game.click().unwrap();
    let velocity = game.set_velocity(Vec3::new(0., 5., 0.)).unwrap();
    assert_eq!(click.status(), Completion::Pending);
    let mut work = backend.drain().into_iter();
    let first = work.next().unwrap();
    assert_eq!(first.command, Command::Click);
    first.complete(Ok(()));
    let second = work.next().unwrap();
    assert_eq!(second.command, Command::SetVelocity(Vec3::new(0., 5., 0.)));
    second.complete(Err(Error::Unavailable("native failure".into())));
    assert_eq!(click.status(), Completion::Done);
    assert_eq!(
        velocity.status(),
        Completion::Failed(Error::Unavailable("native failure".into()))
    );
    assert!(backend.drain().is_empty());
}
#[test]
fn pause_world_change_and_detach_cancel_old_work() {
    let (game, backend) = Bridge::new();
    backend.publish(Some(World(10, 1)), Some(player()), true);
    let old = game.click().unwrap();
    backend.publish(Some(World(10, 2)), Some(player()), true);
    assert_eq!(old.status(), Completion::Failed(Error::WorldChanged));
    let paused = game.click().unwrap();
    backend.publish(Some(World(10, 2)), Some(player()), false);
    assert_eq!(paused.status(), Completion::Failed(Error::Paused));
    assert!(matches!(game.click(), Err(Error::Paused)));
    backend.publish(Some(World(10, 2)), Some(player()), true);
    let pending = game.click().unwrap();
    backend.close();
    assert_eq!(pending.status(), Completion::Failed(Error::Detached));
    assert_eq!(game.player(), Err(Error::Detached));
    assert!(matches!(game.click(), Err(Error::Detached)));
}
#[test]
fn bounded_work_and_abandoned_native_commands() {
    let (game, backend) = Bridge::with_clock(|| 0);
    backend.publish(Some(World(10, 1)), Some(player()), true);
    let first = game.click().unwrap();
    for _ in 1..128 {
        game.click().unwrap();
    }
    assert!(matches!(game.click(), Err(Error::QueueFull)));
    drop(backend.drain());
    assert_eq!(first.status(), Completion::Failed(Error::Abandoned));
    assert!(matches!(
        game.set_velocity(Vec3::new(f32::NAN, 0., 0.)),
        Err(Error::InvalidValue)
    ));
}
#[test]
fn native_clock_controls_expiry_and_snapshot_age() {
    static NOW: AtomicU64 = AtomicU64::new(10);
    let (game, backend) = Bridge::with_clock(|| NOW.load(Ordering::Relaxed));
    backend.publish(Some(World(10, 1)), Some(player()), true);
    let receipt = game.click().unwrap();
    NOW.store(511, Ordering::Relaxed);
    assert!(backend.drain().is_empty());
    assert_eq!(receipt.status(), Completion::Failed(Error::Expired));
    NOW.store(1011, Ordering::Relaxed);
    assert_eq!(game.player(), Err(Error::StaleState));
}
#[test]
fn chat_cursors_are_independent_and_report_overflow() {
    let (game, backend) = Bridge::new();
    assert!(matches!(game.chat_since(0), Err(Error::Unavailable(_))));
    backend.chat_available(Ok(()));
    backend.push_chat(ChatDirection::Sent, None, "こんにちは".into());
    backend.push_chat(ChatDirection::Received, Some("Alex".into()), "hello".into());
    let a = game.chat_since(0).unwrap();
    let b = game.clone().chat_since(0).unwrap();
    assert_eq!(a.messages, b.messages);
    assert_eq!(a.messages[0].text, "こんにちは");
    assert!(game.chat_since(a.cursor).unwrap().messages.is_empty());
    for i in 0..512 {
        backend.push_chat(ChatDirection::Received, None, i.to_string());
    }
    let overflow = game.chat_since(0).unwrap();
    assert!(overflow.missed);
    assert_eq!(overflow.messages.len(), 512);
    backend.close();
    assert!(matches!(game.chat_since(0), Err(Error::Detached)));
}
#[test]
fn atomic_frame_preserves_world_pause_and_completion_rules() {
    let (game, backend) = Bridge::new();
    assert!(backend
        .publish_and_drain(Some(World(1, 1)), Some(player()), true)
        .is_empty());
    let old = game.click().unwrap();
    assert!(backend
        .publish_and_drain(Some(World(1, 2)), Some(player()), true)
        .is_empty());
    assert_eq!(old.status(), Completion::Failed(Error::WorldChanged));
    let ok = game.click().unwrap();
    let mut batch = backend.publish_and_drain(Some(World(1, 2)), Some(player()), true);
    assert_eq!(batch.len(), 1);
    batch.pop().unwrap().complete(Ok(()));
    assert_eq!(ok.status(), Completion::Done);
    let pending = game.click().unwrap();
    assert!(backend
        .publish_and_drain(Some(World(1, 2)), Some(player()), false)
        .is_empty());
    assert_eq!(pending.status(), Completion::Failed(Error::Paused));
    backend.close();
    assert!(backend
        .publish_and_drain(Some(World(1, 2)), Some(player()), true)
        .is_empty());
    assert!(matches!(game.click(), Err(Error::Detached)));
}

#[test]
fn normalizes_finite_vectors_whose_length_exceeds_f32() {
    let normalized = Vec3::new(f32::MAX, f32::MAX, 0.).normalized().unwrap();
    assert!((normalized.x - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
    assert_eq!(normalized.x, normalized.y);
    assert_eq!(normalized.z, 0.);
    assert!((normalized.length() - 1.).abs() < 1e-6);
    for rejected in [f32::NAN, f32::INFINITY, 0., 1e-7] {
        assert!(Vec3::new(rejected, 0., 0.).normalized().is_none());
    }
}

#[test]
fn disabling_the_backend_cancels_queued_requests_even_if_it_is_enabled_again() {
    let (game, backend) = Bridge::with_clock(|| 0);
    backend.publish(Some(World(1, 1)), Some(player()), true);
    let receipt = game.set_velocity(Vec3::default()).unwrap();
    let error = Error::Unavailable("not ready".into());
    backend.commands_available(Err("not ready".into()));
    assert_eq!(receipt.status(), Completion::Failed(error.clone()));
    assert_eq!(game.click().unwrap_err(), error);
    backend.commands_available(Ok(()));
    assert!(backend.drain().is_empty());
    assert!(game.click().is_ok());
}

#[test]
fn an_incomplete_world_sample_cannot_leave_a_player_visible() {
    let (game, backend) = Bridge::new();
    backend.publish(Some(World(1, 1)), Some(player()), true);
    assert!(game.player().is_ok());
    backend.publish(None, Some(player()), true);
    assert_eq!(game.player(), Err(Error::NoWorld));
}

#[test]
fn host_clock_can_query_sdk_state_without_lock_recursion() {
    use std::cell::RefCell;
    use std::sync::mpsc;
    use std::time::Duration;

    thread_local! {
        static HANDLE: RefCell<Option<Game>> = const { RefCell::new(None) };
    }
    fn clock() -> u64 {
        HANDLE.with_borrow(|game| {
            assert!(game.as_ref().unwrap().chat_since(0).is_ok());
        });
        123
    }
    let (sent, received) = mpsc::sync_channel(1);
    let worker = std::thread::spawn(move || {
        let (game, backend) = Bridge::with_clock(clock);
        backend.chat_available(Ok(()));
        HANDLE.with_borrow_mut(|stored| *stored = Some(game.clone()));
        backend.publish(Some(World(1, 1)), Some(player()), true);
        assert_eq!(game.player().unwrap(), player());
        assert!(backend.drain().is_empty());
        HANDLE.with_borrow_mut(|stored| *stored = None);
        sent.send(()).unwrap();
    });
    received.recv_timeout(Duration::from_secs(5)).unwrap();
    worker.join().unwrap();
}
