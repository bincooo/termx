//! System notifications through the XDG desktop notification portal
//! (`ashpd`); this replaces the previous direct `notify-rust` D-Bus client
//! so the `zbus` 6 tree leaves the build graph.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{
    ForegroundExecutor, SharedString, SystemNotification, SystemNotificationResponse, Task,
};

/// The XDG action key invoked when the user activates the notification body
/// rather than a specific action button.
const DEFAULT_ACTION: &str = "default";

type ResponseCallback = Rc<RefCell<Option<Box<dyn FnMut(SystemNotificationResponse)>>>>;

pub(crate) struct SystemNotificationState {
    response_sender: mpsc::UnboundedSender<SystemNotificationResponse>,
    response_receiver: Option<mpsc::UnboundedReceiver<SystemNotificationResponse>>,
    callback: ResponseCallback,
    _response_task: Option<Task<()>>,
}

impl SystemNotificationState {
    pub(crate) fn new() -> Self {
        let (response_sender, response_receiver) = mpsc::unbounded();
        Self {
            response_sender,
            response_receiver: Some(response_receiver),
            callback: Rc::new(RefCell::new(None)),
            _response_task: None,
        }
    }

    pub(crate) fn show(&self, app_name: Option<&str>, notification: SystemNotification) {
        // Through the XDG notification portal (ashpd). Buttons are shown with
        // transport-id action names and matched back when the portal reports
        // an invocation; MetroTerm does not currently use GPUI system
        // notifications, so this path only needs to stay harmless.
        let app_id = app_name.unwrap_or("gpui").to_owned();
        let title = notification.title.to_string();
        let body = notification.body.to_string();
        let tag = notification.tag.clone();
        let mut portal_notification = ashpd::desktop::notification::Notification::new(title.as_str())
            .body(body.as_str())
            .default_action(DEFAULT_ACTION);
        let mut action_ids = HashMap::new();
        for (index, action) in notification.actions.iter().enumerate() {
            let transport_id = format!("gpui-action-{index}");
            portal_notification = portal_notification.button(
                ashpd::desktop::notification::Button::new(&action.label, &transport_id),
            );
            action_ids.insert(transport_id, action.id.clone());
        }

        let sender = self.response_sender.clone();
        let spawn_result = std::thread::Builder::new()
            .name("system-notification".to_string())
            .spawn(move || {
                let result = futures::executor::block_on(async move {
                    use futures::StreamExt as _;
                    let proxy = ashpd::desktop::notification::NotificationProxy::new().await?;
                    proxy
                        .add_notification(&app_id, portal_notification)
                        .await?;
                    let mut actions = proxy.receive_action_invoked().await?;
                    while let Some(action) = actions.next().await {
                        let transport_id = action.name().to_owned();
                        let Some(action_id) = response_action_id(&transport_id, &action_ids)
                        else {
                            log::warn!(
                                "system notification returned unknown action {transport_id:?}"
                            );
                            continue;
                        };
                        sender
                            .unbounded_send(SystemNotificationResponse {
                                tag: tag.clone(),
                                action_id,
                            })
                            .ok();
                    }
                    Ok::<(), ashpd::Error>(())
                });
                if let Err(error) = result {
                    log::warn!("failed to show system notification: {error}");
                }
            });
        if let Err(error) = spawn_result {
            log::warn!("failed to spawn system notification thread: {error}");
        }
    }
    pub(crate) fn dismiss(&self, _tag: &str) {
        // The XDG notifications protocol only allows closing via the
        // server-assigned id on a live handle, which `wait_for_action`
        // consumes; stale notifications simply age out of the shade.
    }

    pub(crate) fn on_response(
        &mut self,
        executor: &ForegroundExecutor,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        *self.callback.borrow_mut() = Some(callback);

        // Responses arrive from per-notification threads; this task hands
        // them to the registered callback on the main thread.
        if let Some(mut receiver) = self.response_receiver.take() {
            let callback = self.callback.clone();
            self._response_task = Some(executor.spawn(async move {
                while let Some(response) = receiver.next().await {
                    // Take the callback out for the call: it may re-enter the
                    // platform or replace itself.
                    let taken = callback.borrow_mut().take();
                    if let Some(mut taken) = taken {
                        taken(response);
                        callback.borrow_mut().get_or_insert(taken);
                    }
                }
            }));
        }
    }
}

fn response_action_id(
    transport_id: &str,
    action_ids: &HashMap<String, SharedString>,
) -> Option<Option<SharedString>> {
    if transport_id == DEFAULT_ACTION {
        Some(None)
    } else {
        action_ids.get(transport_id).cloned().map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_action_ids_do_not_collide_with_transport_action_ids() {
        let action_ids = HashMap::from([
            ("gpui-action-0".to_string(), SharedString::from("default")),
            ("gpui-action-1".to_string(), SharedString::from("__closed")),
        ]);

        assert_eq!(response_action_id(DEFAULT_ACTION, &action_ids), Some(None));
        assert_eq!(
            response_action_id("gpui-action-0", &action_ids),
            Some(Some("default".into()))
        );
        assert_eq!(
            response_action_id("gpui-action-1", &action_ids),
            Some(Some("__closed".into()))
        );
        assert_eq!(response_action_id("unknown", &action_ids), None);
    }
}
