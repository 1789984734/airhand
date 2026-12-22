//! Only the profile worker writes controller settings. Removing or moving a
//! shared address requires a separate, acknowledged stop in the relay list.
use super::*;

pub(super) struct Editor {
    original: Option<SavedRelay>,
    remembered: Option<String>,
    name: Entity<InputState>,
    address: Entity<InputState>,
    pin: Entity<InputState>,
    relay_token: Entity<InputState>,
}

pub(super) struct HostTokenEditor {
    pub server: String,
    pub input: Entity<InputState>,
}

fn secret_field(
    placeholder: &'static str,
    value: String,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
            .masked(true)
    })
}

impl Editor {
    fn entry(&self, cx: &App) -> anyhow::Result<SavedRelay> {
        SavedRelay::new(
            &self.name.read(cx).value(),
            &self.address.read(cx).value(),
            &self.pin.read(cx).value(),
        )?
        .with_relay_token(&self.relay_token.read(cx).value())
    }

    fn remembered_pin(&self, cx: &App) -> Option<&str> {
        let original = self.original.as_ref()?;
        if original.server != self.address.read(cx).value().trim()
            || !self.pin.read(cx).value().trim().is_empty()
        {
            return None;
        }
        self.remembered.as_deref()
    }
}

fn address_lock(status: Option<&AppStatus>, server: &str) -> Option<&'static str> {
    // In controller-only mode the profile has no authority over any host.
    let status = status?;
    let Some(relays) = live_relays(status) else {
        return Some(tr(
            "请先连接本机被控端，确认共享状态后才能更改地址或移除服务器。",
            "Reconnect to the local host to check sharing before changing or removing this address.",
        ));
    };
    relays
        .iter()
        .any(|r| r.relay.choice.server == server && r.relay.enabled)
        .then(|| tr(
            "要更改地址或移除服务器，请先在服务器列表中停止通过此地址共享本机。",
            "To change or remove this address, stop sharing on this relay in the relay list first.",
        ))
}

fn check_address(server: &str, cx: &App) -> Option<&'static str> {
    let shell = Shell::get(cx);
    let status = shell.as_ref().map(|s| s.hub.borrow());
    address_lock(status.as_deref(), server)
}

impl Hub {
    pub(super) fn edit_relay(
        &mut self,
        relay: &SavedRelay,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.busy() {
            return;
        }
        // Read TOFU off the UI thread on entry. Never turn a remembered
        // certificate into an explicit pin without the user's request.
        let original = relay.clone();
        self.relay_task(
            move |p| {
                p.relay_settings()?
                    .into_iter()
                    .find(|(relay, _)| *relay == original)
                    .ok_or_else(|| {
                        anyhow::anyhow!(tr(
                            "服务器已更改，请重新选择。",
                            "Relay changed. Select it again.",
                        ))
                    })
            },
            |hub, result, w, cx| {
                if hub.page != Page::Settings(Tab::Connections) {
                    return;
                }
                match result {
                    Ok((original, remembered)) => {
                        hub.show_editor(Some(original), remembered, None, w, cx)
                    }
                    Err(e) => {
                        hub.notice = Some(format!(
                            "{} {e:#}",
                            tr("无法读取服务器设置：", "Cannot read relay settings:")
                        ));
                    }
                }
            },
            w,
            cx,
        );
    }

    pub(super) fn show_editor(
        &mut self,
        original: Option<SavedRelay>,
        remembered: Option<String>,
        from_host: Option<&ServerChoice>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.busy() {
            return;
        }
        if let Some(choice) = from_host
            && self
                .checked_host(
                    |_, hosts| hosts.iter().any(|r| &r.relay.choice == choice),
                    cx,
                )
                .is_none()
        {
            return;
        }
        let (name, address, pin) = match (&original, from_host) {
            (Some(r), _) => (r.name.clone(), r.server.clone(), r.fingerprint.clone()),
            (None, Some(c)) => (String::new(), c.server.clone(), c.fingerprint.clone()),
            (None, None) => Default::default(),
        };
        let name = field("", name, w, cx);
        let address = field("relay.example.com:4433", address, w, cx);
        let pin = field("SHA-256", pin, w, cx);
        let relay_token = secret_field(
            tr("可选 · 私有中继准入密钥", "Optional relay access token"),
            original
                .as_ref()
                .map(|r| r.relay_token.clone())
                .unwrap_or_default(),
            w,
            cx,
        );
        for input in [&name, &address, &pin, &relay_token] {
            cx.subscribe_in(input, w, |this, _, event: &InputEvent, w, cx| match event {
                InputEvent::Change => {
                    this.notice = None;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.save_relay(false, w, cx),
                _ => {}
            })
            .detach();
        }
        cx.focus_view(&name, w);
        self.settings.editor = Some(Editor {
            original,
            remembered,
            name,
            address,
            pin,
            relay_token,
        });
        self.notice = None;
        cx.notify();
    }

    fn save_relay(&mut self, removing: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.busy() {
            return;
        }
        let Some(editor) = &self.settings.editor else {
            return;
        };
        let original = editor.original.clone();
        let replacement = if removing {
            if original.is_none() {
                return;
            }
            None
        } else {
            match editor.entry(cx) {
                Ok(entry)
                    if original
                        .as_ref()
                        .is_none_or(|old| old.server != entry.server)
                        && self
                            .profile(cx)
                            .relays
                            .iter()
                            .any(|r| r.server == entry.server) =>
                {
                    self.notice = Some(tr(
                        "控制端已保存此地址，请在列表中编辑已有服务器。",
                        "This address is already saved. Edit the existing controller relay instead.",
                    ).into());
                    cx.notify();
                    return;
                }
                Ok(entry) => Some(entry),
                Err(e) => {
                    self.notice = Some(format!(
                        "{} {e:#}",
                        tr(
                            "请检查名称、地址、证书指纹和准入密钥：",
                            "Check the name, address, certificate fingerprint and access token:"
                        )
                    ));
                    cx.notify();
                    return;
                }
            }
        };
        let Some(old) = original.as_ref().filter(|old| {
            replacement
                .as_ref()
                .is_none_or(|r| r.server != old.server || r.fingerprint != old.fingerprint)
        }) else {
            self.store_relay(original, replacement, w, cx);
            return;
        };
        let current = format!("{}\nSHA-256: {}", old.server, certificate(&old.fingerprint));
        let (title, detail, accept) = match &replacement {
            Some(next) => (
                tr("更改控制端服务器？", "Change controller relay?"),
                format!(
                    "{} {current}\n\n{} {}\nSHA-256: {}\n\n{}",
                    tr("当前：", "Current:"),
                    tr("更改为：", "New:"),
                    next.server,
                    certificate(&next.fingerprint),
                    tr(
                        "请核实地址和指纹。本机共享设置不会更改。",
                        "Verify the address and certificate. Hosting settings will not change."
                    ),
                ),
                tr("保存更改", "Save changes"),
            ),
            None => (
                tr("从控制端移除服务器？", "Remove relay from controller?"),
                format!(
                    "{current}\n\n{}",
                    tr(
                        "保留设备和证书记录。不会删除本机的共享设置或凭据。",
                        "Devices and certificate history are kept. This does not remove host settings or credentials.",
                    )
                ),
                tr("移除", "Remove"),
            ),
        };
        self.confirm_relay(
            title,
            &detail,
            accept,
            move |hub, w, cx| {
                hub.store_relay(original, replacement, w, cx);
            },
            w,
            cx,
        );
    }

    pub(super) fn show_host_token(&mut self, server: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.busy()
            || self
                .checked_host(
                    |_, hosts| hosts.iter().any(|h| h.relay.choice.server == server),
                    cx,
                )
                .is_none()
        {
            return;
        }
        let input = secret_field(
            tr("留空保存将清除密钥", "Leave empty and save to clear"),
            String::new(),
            w,
            cx,
        );
        cx.subscribe_in(&input, w, |this, _, event: &InputEvent, w, cx| match event {
            InputEvent::Change => {
                this.notice = None;
                cx.notify();
            }
            InputEvent::PressEnter { .. } => this.save_host_token(w, cx),
            _ => {}
        })
        .detach();
        cx.focus_view(&input, w);
        self.settings.editor = None;
        self.settings.host_token = Some(HostTokenEditor {
            server: server.to_owned(),
            input,
        });
        self.notice = None;
        cx.notify();
    }

    fn save_host_token(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.busy() {
            return;
        }
        let Some(editor) = &self.settings.host_token else {
            return;
        };
        let server = editor.server.clone();
        let token = editor.input.read(cx).value().to_string();
        let edit = match RelayTokenEdit::new(&server, &token) {
            Ok(edit) => edit,
            Err(_) => {
                self.notice = Some(
                    tr(
                        "准入密钥最多 512 字节且不能包含控制字符。",
                        "The access token must be at most 512 bytes and contain no control characters.",
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
        };
        let server_check = edit.server.clone();
        let Some(shell) = self.checked_host(
            move |_, hosts| hosts.iter().any(|h| h.relay.choice.server == server_check),
            cx,
        ) else {
            return;
        };
        self.settings.applying = true;
        cx.spawn_in(w, async move |this, cx| {
            let result = shell.set_relay_token(edit).await;
            let _ = this.update_in(cx, |hub, _, cx| {
                hub.settings.applying = false;
                match result {
                    Ok(()) => {
                        hub.settings.host_token = None;
                        hub.notice = Some(
                            tr("已更新被控端准入密钥。", "Host relay access token updated.").into(),
                        );
                    }
                    Err(e) => {
                        hub.notice = Some(format!(
                            "{} {e:#}",
                            tr(
                                "未能保存被控端准入密钥：",
                                "Could not save the host relay access token:"
                            )
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn host_token_form(&self, editor: &HostTokenEditor, cx: &mut Context<Self>) -> Div {
        let busy = self.settings.busy();
        section("server", tr("被控端准入密钥", "Host relay access token"))
            .child(note(editor.server.clone()))
            .child(note(tr(
                "用于本机作为被控端在该服务器上注册（对应服务端 AIRHAND_RELAY_TOKEN），与控制端准入密钥相互独立，保存在本机 config.toml。为安全起见不回显已保存的密钥：输入新密钥并保存即替换，留空并保存将清除密钥（用于开放服务器）。",
                "Used when this machine registers as a host on this relay (the server's AIRHAND_RELAY_TOKEN). Independent of the controller token and stored in this machine's config.toml. Saved tokens are never shown: enter a new token and save to replace, or leave empty and save to clear (for an open relay).",
            )))
            .child(Input::new(&editor.input).mask_toggle().disabled(busy))
            .child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel-host-token")
                            .disabled(busy)
                            .label(tr("取消", "Cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.settings.host_token = None;
                                this.notice = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("save-host-token")
                            .primary()
                            .disabled(busy)
                            .loading(busy)
                            .label(tr("保存", "Save"))
                            .on_click(cx.listener(|this, _, w, cx| this.save_host_token(w, cx))),
                    ),
            )
    }

    fn store_relay(
        &mut self,
        original: Option<SavedRelay>,
        replacement: Option<SavedRelay>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings
            .editor
            .as_ref()
            .is_none_or(|editor| editor.original != original)
        {
            return;
        }
        // Sharing may have changed while the native prompt was open.
        if let Some(old) = &original
            && replacement.as_ref().is_none_or(|r| r.server != old.server)
            && let Some(reason) = check_address(&old.server, cx)
        {
            self.notice = Some(reason.into());
            cx.notify();
            return;
        }
        self.notice = None;
        let removing = replacement.is_none();
        self.relay_task(
            move |p| p.edit_relay(original.as_ref(), replacement),
            move |hub, result, _, _| match result {
                Ok(()) => {
                    hub.settings.close_editor();
                    let message = if removing {
                        tr(
                            "已从控制端移除服务器。设备和证书记录仍保留。",
                            "Relay removed from the controller. Devices and certificate history were kept.",
                        )
                    } else {
                        tr(
                            "已保存控制端服务器。本机共享设置未更改。",
                            "Controller relay saved. Hosting settings are unchanged.",
                        )
                    };
                    hub.notice = Some(message.into());
                }
                Err(e) => {
                    hub.notice = Some(format!(
                        "{} {e:#}",
                        tr("未能保存控制端服务器：", "Could not save controller relay:")
                    ));
                }
            },
            w,
            cx,
        );
    }

    pub(super) fn relay_form(&self, editor: &Editor, cx: &mut Context<Self>) -> Div {
        let title = if editor.original.is_some() {
            tr("编辑服务器", "Edit relay")
        } else {
            tr("添加服务器", "Add relay")
        };
        let busy = self.settings.busy();
        let lock = editor
            .original
            .as_ref()
            .and_then(|r| check_address(&r.server, cx));
        let mut form = section("server", title)
            .child(note(if editor.original.is_some() {
                tr("仅更改控制端。本机共享的证书设置不会更改。",
                   "Only the controller changes. The host keeps its own certificate setting.")
            } else {
                tr("添加后将使用此服务器，不会自动开启本机共享。",
                   "Adding a relay selects it without turning on sharing.")
            }))
            .child(note(tr(
                "显示名称（可选，最多 60 个字符）",
                "Display name (optional, up to 60 characters)",
            )))
            .child(Input::new(&editor.name).disabled(busy))
            .child(note(tr("服务器地址与端口（IPv6 地址请加方括号）", "Server address and port (bracket IPv6 addresses)")))
            .child(Input::new(&editor.address).disabled(busy || lock.is_some()))
            .children(lock.map(note))
            .child(note(tr("证书指纹（可选 · 64 位十六进制）", "Certificate fingerprint (optional · 64 hex digits)")))
            .child(Input::new(&editor.pin).disabled(busy))
            .child(note(tr(
                "请向管理员核实 SHA-256 指纹。留空时会记住首次连接的证书，清空指纹不会删除已记住的证书。",
                "Verify the SHA-256 fingerprint with the administrator. Leave it blank to remember the first certificate. Clearing a pin does not erase trust history.",
            )))
            .child(note(tr(
                "准入密钥（可选 · 私有中继）",
                "Access token (optional · private relay)",
            )))
            .child(Input::new(&editor.relay_token).mask_toggle().disabled(busy))
            .child(note(tr(
                "对应服务端的 AIRHAND_RELAY_TOKEN。开放服务器留空；密钥只保存在本机私有配置中。",
                "Matches the server's AIRHAND_RELAY_TOKEN. Leave blank for an open relay; stored only in this device's private profile.",
            )));
        if let Some(fp) = editor.remembered_pin(cx) {
            form = form.child(
                column()
                    .gap_2()
                    .rounded_lg()
                    .bg(wash())
                    .p_3()
                    .child(
                        row()
                            .flex_wrap()
                            .justify_between()
                            .child(note(tr("首次连接时记住的证书", "Remembered certificate")))
                            .child(
                                Button::new("pin-remembered")
                                    .small()
                                    .disabled(busy)
                                    .label(tr("填入指纹", "Use fingerprint"))
                                    .on_click(cx.listener(|this, _, w, cx| {
                                        if let Some(editor) = &this.settings.editor
                                            && let Some(pin) = editor.remembered_pin(cx)
                                        {
                                            editor.pin.update(cx, |s, cx| {
                                                s.set_value(pin.to_owned(), w, cx)
                                            });
                                            cx.notify();
                                        }
                                    })),
                            ),
                    )
                    .child(div().text_size(px(13.)).child(certificate(fp))),
            );
        }
        let mut actions = row().flex_wrap().justify_end();
        if editor.original.is_some() {
            actions = actions
                .child(
                    Button::new("remove-relay")
                        .ghost()
                        .icon(icon("trash", 16.))
                        .label(tr("移除服务器", "Remove relay"))
                        .disabled(busy || lock.is_some())
                        .on_click(cx.listener(|this, _, w, cx| this.save_relay(true, w, cx))),
                )
                .child(div().flex_1());
        }
        form.child(
            actions
                .child(
                    Button::new("cancel-relay")
                        .disabled(busy)
                        .label(tr("取消", "Cancel"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.settings.close_editor();
                            this.notice = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("save-relay")
                        .primary()
                        .disabled(busy)
                        .loading(busy)
                        .label(tr("保存", "Save"))
                        .on_click(cx.listener(|this, _, w, cx| this.save_relay(false, w, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{AppStatus, HostRelay, RelayStatus, ServerChoice, address_lock};

    #[test]
    fn require_a_stopped_registration_before_moving_or_removing_a_shared_address() {
        let mut status = AppStatus::default();
        status.host.relays.push(RelayStatus::new(HostRelay {
            choice: ServerChoice {
                server: "home:1".into(),
                fingerprint: String::new(),
            },
            enabled: true,
        }));
        assert!(address_lock(None, "home:1").is_none());
        assert!(address_lock(Some(&status), "home:1").is_some());
        assert!(address_lock(Some(&status), "work:1").is_none());
        status.host.relays[0].relay.enabled = false;
        assert!(address_lock(Some(&status), "home:1").is_none());
        status.service = Some(airhand_host::status::ServiceStatus {
            connected: false,
            running: true,
            elsewhere: true,
            autostart: false,
        });
        assert!(address_lock(Some(&status), "home:1").is_some());
    }
}
