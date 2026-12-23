//! The Wayland pointer gestures protocol's touchpad pinch.

use std::sync::Mutex;

use sctk::reexports::client::globals::GlobalList;
use sctk::reexports::client::protocol::wl_pointer::WlPointer;
use sctk::reexports::client::{delegate_noop, Connection, Dispatch, QueueHandle};
use sctk::reexports::protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1::{self, ZwpPointerGesturePinchV1},
    zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
};

use crate::event::{DeviceId, TouchPhase, WindowEvent};
use crate::pinch_scale::PinchScale;
use crate::platform_impl::wayland::{self, state::WinitState, WindowId};

pub(crate) struct PointerGestures(ZwpPointerGesturesV1);

impl PointerGestures {
    pub(crate) fn bind(globals: &GlobalList, queue: &QueueHandle<WinitState>) -> Option<Self> {
        globals.bind(queue, 1..=1, ()).ok().map(Self)
    }

    pub(crate) fn pinch(
        &self,
        pointer: &WlPointer,
        queue: &QueueHandle<WinitState>,
    ) -> PinchGesture {
        PinchGesture(
            self.0
                .get_pinch_gesture(pointer, queue, PinchData::default()),
        )
    }
}

#[derive(Debug)]
pub(crate) struct PinchGesture(ZwpPointerGesturePinchV1);

impl Drop for PinchGesture {
    fn drop(&mut self) {
        self.0.destroy();
    }
}

#[derive(Default)]
struct PinchData(Mutex<Option<(WindowId, PinchScale)>>);

delegate_noop!(WinitState: ignore ZwpPointerGesturesV1);

impl Dispatch<ZwpPointerGesturePinchV1, PinchData> for WinitState {
    fn event(
        state: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: zwp_pointer_gesture_pinch_v1::Event,
        data: &PinchData,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Ok(mut gesture) = data.0.lock() else {
            return;
        };
        match event {
            zwp_pointer_gesture_pinch_v1::Event::Begin { surface, .. } => {
                let window_id = wayland::make_wid(&surface);
                *gesture = state.windows.get_mut().contains_key(&window_id).then(|| {
                    let mut scale = PinchScale::default();
                    scale.begin();
                    (window_id, scale)
                });
            }
            zwp_pointer_gesture_pinch_v1::Event::Update { scale, .. } => {
                if let Some((window_id, pinch)) = gesture.as_mut() {
                    if let Some(delta) = pinch.update(scale) {
                        state.events_sink.push_window_event(
                            WindowEvent::PinchGesture {
                                device_id: DeviceId(crate::platform_impl::DeviceId::Wayland(
                                    wayland::DeviceId,
                                )),
                                delta,
                                phase: TouchPhase::Moved,
                            },
                            *window_id,
                        );
                    }
                }
            }
            zwp_pointer_gesture_pinch_v1::Event::End { .. } => {
                *gesture = None;
            }
            _ => (),
        }
    }
}
