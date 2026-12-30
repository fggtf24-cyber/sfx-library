use crate::{Call, Event, Proxy, notify, reply};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use tao::{
    dpi::LogicalSize,
    event_loop::EventLoopWindowTarget,
    window::{Window, WindowBuilder},
};
use wry::{WebContext, WebView, WebViewBuilder};
pub struct Site {
    view: WebView,
    pub window: Window,
    pending: HashSet<u64>,
}
#[derive(Default)]
pub struct Sites(HashMap<String, Site>);
impl Sites {
    pub fn close(&mut self, key: &str, p: &Proxy) {
        if let Some(site) = self.0.remove(key) {
            for id in site.pending {
                reply(p, id, Err(anyhow::anyhow!("Tab closed")))
            }
        }
    }
    pub fn close_window(&mut self, id: tao::window::WindowId, p: &Proxy) {
        if let Some(k) = self
            .0
            .iter()
            .find(|(_, s)| s.window.id() == id)
            .map(|(k, _)| k.clone())
        {
            self.close(&k, p);
        }
    }
    pub fn result(&mut self, key: String, data: Value, p: &Proxy) {
        if let Some(site) = self.0.get_mut(&key) {
            if let Some(url) = data["media"].as_str() {
                if url.starts_with("https://") {
                    notify(p, "webMedia", json!({"wcId":key,"url":url}));
                }
            } else if let Some(id) = data["id"].as_u64()
                && site.pending.remove(&id)
            {
                reply(
                    p,
                    id,
                    if let Some(e) = data["error"].as_str() {
                        Err(anyhow::anyhow!("{e}"))
                    } else {
                        Ok(data["value"].clone())
                    },
                );
            }
        }
    }
    pub fn handle(
        &mut self,
        c: &Call,
        target: &EventLoopWindowTarget<Event>,
        ctx: &mut WebContext,
        p: &Proxy,
        extensions: &mut crate::extensions::Settings,
    ) -> Result<bool> {
        let key = c.args[0].as_str().context("site")?;
        ensure!(
            matches!(
                key,
                "artlist" | "epidemic" | "freesound" | "pixabay" | "youtube" | "login"
            ),
            "Invalid site"
        );
        if c.cmd == "closeSite" {
            self.close(key, p);
            return Ok(true);
        }
        if !self.0.contains_key(key) {
            let login = key == "login";
            ensure!(!login || c.cmd == "navigate", "Login closed");
            let window = WindowBuilder::new()
                .with_title("SFX Library · Sign in")
                .with_visible(login)
                .with_focused(login)
                .with_inner_size(if login {
                    LogicalSize::new(520., 740.)
                } else {
                    LogicalSize::new(1280., 850.)
                })
                .build(target)?;
            let hook = include_str!("../webpreload.js")
                .split("function mediaHook()")
                .nth(1)
                .unwrap()
                .split("webFrame.executeJavaScript")
                .next()
                .unwrap();
            let script = format!(
                r#"(()=>{{function mediaHook(){hook}
 mediaHook();
 if(location.hostname.endsWith('youtube.com')&&typeof MediaSource!=='undefined')youtubeHook();
 addEventListener('message',e=>{{if(e.source===window && typeof e.data?.__sfxMedia==='string')window.ipc.postMessage(JSON.stringify({{media:e.data.__sfxMedia}}))}});
 }})()"#
            );
            let k = key.to_string();
            let send = p.clone();
            let builder = WebViewBuilder::new_with_web_context(ctx)
                .with_autoplay(true)
                .with_initialization_script(script)
                .with_navigation_handler(|s| s.starts_with("https://") || s == "about:blank")
                .with_ipc_handler(move |req| {
                    if let Ok(v) = serde_json::from_str(req.body()) {
                        let _ = send.send_event(Event::Site(k.clone(), v));
                    }
                })
                .with_url("about:blank");
            let view = extensions.build(builder, &window)?;
            self.0.insert(
                key.to_string(),
                Site {
                    view,
                    window,
                    pending: HashSet::new(),
                },
            );
        }
        let site = self.0.get_mut(key).unwrap();
        match c.cmd.as_str() {
            "navigate" => {
                let url = c.args[1].as_str().context("url")?;
                ensure!(url.starts_with("https://"), "HTTPS required");
                site.view.load_url(url)?;
            }
            "muteSite" => {
                let mute = c.args[1] == true;
                site.view.evaluate_script(&format!(
                    "document.querySelectorAll('audio,video').forEach(el=>el.muted={mute})"
                ))?;
            }
            "tabJs" => {
                let code = c.args[1].as_str().context("script")?;
                let id = c.id;
                if site.pending.len() > 128 {
                    site.pending.clear()
                }
                site.view.evaluate_script(&format!(r#"(async()=>{{try{{const value=await ({code});window.ipc.postMessage(JSON.stringify({{id:{id},value}}))}}catch(e){{window.ipc.postMessage(JSON.stringify({{id:{id},error:String(e)}}))}}}})()"#))?;
                site.pending.insert(id);
                return Ok(false);
            }
            _ => anyhow::bail!("Unknown action"),
        }
        Ok(true)
    }
}
