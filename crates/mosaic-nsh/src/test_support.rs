use nsh_core::{
    ApproxTextEngine, Core, EventKind, EventPayload, MountBatch, MountItem, NodeId, Points, Size,
    element::{Environment, JsEvent, Root},
    platform::{Idiom, InputModality, Os},
    tailwind::state,
    time::Clock,
};

pub fn mount(root: Root, channel: &str, width: f32) -> (Core<ApproxTextEngine>, MountBatch) {
    let window = Size::new(Points(width), Points(568.0));
    let mut app = Core::new(ApproxTextEngine, window);
    app.set_environment(Environment {
        window,
        os: Os::Windows,
        idiom: Idiom::Desktop,
        ..Default::default()
    });
    let mut access = nsh_core::access::Access::default();
    access.declared.host.push(channel.to_owned());
    app.set_access(access.into());
    for set in crate::ui_sets() {
        app.extend_components(set);
    }
    app.mount_root(&root);
    let batch = app.commit().expect("surface mounted");
    (app, batch)
}

pub fn control(batch: &MountBatch, label: &str) -> Option<NodeId> {
    batch.items.iter().find_map(|item| match item {
        MountItem::ViewProps { id, props }
            if props.accessibility.label.as_deref() == Some(label) =>
        {
            Some(*id)
        }
        _ => None,
    })
}

pub fn text_contains(batch: &MountBatch, fragment: &str) -> bool {
    batch
        .items
        .iter()
        .any(|item| matches!(item, MountItem::Text { text, .. } if text.text.contains(fragment)))
}

pub fn assert_hint(
    app: &mut Core<ApproxTextEngine>,
    id: NodeId,
    modality: InputModality,
    label: &str,
) -> MountBatch {
    let clock = Clock::manual(std::time::SystemTime::UNIX_EPOCH);
    let _clock = clock.enter();
    app.set_input_modality(modality);
    if modality == InputModality::Pointer {
        let mouse = EventPayload::Mouse(nsh_core::MouseEvent::default());
        app.component_event(id, EventKind::MouseEnter, &mouse);
        app.commit();
        clock.advance_to(nsh_core::time::now() + std::time::Duration::from_millis(500));
        app.run_component_tasks();
    } else {
        app.set_states(id, state::FOCUSED);
        app.component_event(id, EventKind::Focus, &EventPayload::None);
    }
    let batch = app.commit();
    let mut events = Vec::new();
    app.take_events(&mut events);
    for event in events {
        if let JsEvent::Event(id, EventKind::Show, payload) = event {
            app.component_event(id, EventKind::Show, &payload);
        }
    }
    let overlay = app.commit().expect("hint overlay");
    assert!(
        text_contains(&overlay, label),
        "{modality:?} must disclose {label}"
    );
    batch.unwrap_or(overlay)
}
