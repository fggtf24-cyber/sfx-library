//! Only remote site views use these settings. The UI never loads user extensions.
use crate::Call;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tao::window::Window;
use wry::{WebView, WebViewBuilder};

const DEFAULTS: &str = "doubleclick.net googlesyndication.com googleadservices.com googletagmanager.com google-analytics.com adservice.google.com ads.youtube.com adnxs.com adroll.com adsrvr.org advertising.com amazon-adsystem.com criteo.com criteo.net hotjar.com rubiconproject.com taboola.com outbrain.com scorecardresearch.com pubmatic.com openx.net casalemedia.com quantserve.com ads-twitter.com adform.net smartadserver.com";
pub struct Settings {
    file: PathBuf,
    prefs: Prefs,
    errors: std::collections::HashMap<PathBuf, String>,
    filters: Option<HashSet<String>>,
    offline: bool,
}
#[derive(Default, serde::Serialize, serde::Deserialize, Clone)]
struct Prefs {
    disabled: bool,
    paths: Vec<PathBuf>,
}
fn read_manifest(path: &Path) -> Result<Value> {
    let file = path.join("manifest.json");
    ensure!(file.metadata()?.len() < 2_000_000, "Manifest too large");
    let m: Value = serde_json::from_slice(&fs::read(file)?)?;
    ensure!(
        m["name"].is_string()
            && m["version"].is_string()
            && matches!(m["manifest_version"].as_u64(), Some(2 | 3)),
        "Invalid manifest"
    );
    Ok(m)
}
fn domain(s: &str) -> bool {
    s.len() < 254
        && s.contains('.')
        && s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
}
fn refresh(file: &Path) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut list = HashSet::new();
    for source in [
        "https://easylist.to/easylist/easylist.txt",
        "https://easylist.to/easylist/easyprivacy.txt",
        "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt",
    ] {
        let path = tmp.path().join("list");
        if crate::update::download(source, &path, 24_000_000).is_err() {
            continue;
        }
        for line in fs::read_to_string(path)?.lines() {
            if let Some(host) = line
                .strip_prefix("||")
                .and_then(|s| s.strip_suffix('^'))
                .filter(|s| domain(s))
            {
                list.insert(host.to_owned());
                if list.len() >= 40000 {
                    break;
                }
            }
        }
    }
    ensure!(list.len() > 100, "Missing filter lists");
    let mut out = tempfile::NamedTempFile::new_in(file.parent().unwrap())?;
    for host in list {
        writeln!(out, "{host}")?
    }
    out.persist(file)?;
    Ok(())
}
impl Settings {
    pub fn load(home: &Path, offline: bool) -> Result<Self> {
        let file = home.join("browser.json");
        let prefs = if offline {
            let path = home.join("test-extension");
            fs::create_dir_all(&path)?;
            fs::write(path.join("manifest.json"),json!({"manifest_version":3,"name":"SFX smoke","version":"1.0","content_scripts":[{"matches":["https://*.example.com/*"],"js":["hello.js"]}]}).to_string())?;
            fs::write(path.join("hello.js"), "window.sfxTest=true;")?;
            Prefs {
                disabled: false,
                paths: vec![path],
            }
        } else if file.exists() {
            serde_json::from_slice(&fs::read(&file)?)?
        } else {
            Prefs {
                disabled: home
                    .parent()
                    .is_some_and(|p| p.join("adblock-off").exists()),
                ..Default::default()
            }
        };
        Ok(Self {
            file,
            prefs,
            errors: Default::default(),
            filters: None,
            offline,
        })
    }
    pub fn command(&mut self, c: &Call, window: &Window) -> Result<Value> {
        let mut prefs = self.prefs.clone();
        let result=match c.cmd.as_str(){
        "ublock"=>{
            let Some(on)=c.args[0].as_bool() else{return Ok(json!(!prefs.disabled))};
            prefs.disabled = !on;
            json!(on)
        }
        "extensions"=>return Ok(Value::Array(prefs.paths.iter().map(|path|match read_manifest(path){
            Ok(m)=>json!({"path":path,"name":m["name"],"version":m["version"],"error":self.errors.get(path)}),
            Err(e)=>json!({"path":path,"error":e.to_string()})
        }).collect())),
        "addExtension"=>{
            let Some(path)=rfd::FileDialog::new().set_parent(window).pick_folder() else{return Ok(Value::Null)};
            let m=read_manifest(&path)?;
            #[cfg(target_os="macos")]
            content_scripts(&path,&m)?;
            if !prefs.paths.contains(&path){prefs.paths.push(path.clone())}
            self.errors.remove(&path);
            json!({"path":path,"name":m["name"],"version":m["version"]})
        }
        "removeExtension"=>{prefs.paths.retain(|p|p.to_str()!=c.args[0].as_str()); Value::Null}
        _=>anyhow::bail!("Unknown command")
    };
        let mut out = tempfile::NamedTempFile::new_in(self.file.parent().context("Profile")?)?;
        serde_json::to_writer(&mut out, &prefs)?;
        out.persist(&self.file)?;
        self.prefs = prefs;
        Ok(result)
    }
    fn domains(&mut self) -> &HashSet<String> {
        self.filters.get_or_insert_with(|| {
            let file = self.file.with_file_name("blocked-domains.txt");
            let mut set: HashSet<_> = DEFAULTS.split_whitespace().map(str::to_owned).collect();
            if let Ok(cache) = fs::read_to_string(&file) {
                set.extend(
                    cache
                        .lines()
                        .filter(|s| domain(s))
                        .take(40000)
                        .map(str::to_owned),
                );
            }
            if !self.offline
                && !file
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age.as_secs() < 604800))
            {
                std::thread::spawn(move || {
                    let _ = refresh(&file);
                });
            }
            set
        })
    }
    pub fn build(&mut self, builder: WebViewBuilder<'_>, window: &Window) -> Result<WebView> {
        self.errors.clear();
        #[cfg(windows)]
        let builder = {
            use wry::WebViewBuilderExtWindows;
            builder.with_browser_extensions_enabled(true)
        };
        #[cfg(target_os = "macos")]
        let builder = {
            let mut builder = builder;
            for path in &self.prefs.paths {
                match read_manifest(path).and_then(|m| content_scripts(path, &m)) {
                    Ok(s) => builder = builder.with_initialization_script(s),
                    Err(e) => {
                        self.errors.insert(path.clone(), e.to_string());
                    }
                }
            }
            builder
        };
        let view = builder.build(window).context("Create site view")?;
        #[cfg(windows)]
        windows_extensions(self, &view).context("Configure extensions")?;
        if !self.prefs.disabled {
            block(&view, self.domains()).context("Configure filters")?;
        }
        Ok(view)
    }
}
#[cfg(windows)]
fn windows_extensions(settings: &mut Settings, view: &WebView) -> Result<()> {
    use std::{cell::RefCell, rc::Rc};
    use webview2_com::{
        BrowserExtensionRemoveCompletedHandler, Microsoft::Web::WebView2::Win32::*,
        ProfileAddBrowserExtensionCompletedHandler, ProfileGetBrowserExtensionsCompletedHandler,
        take_pwstr,
    };
    use windows::core::{HSTRING, Interface, PWSTR};
    use wry::WebViewExtWindows;
    // All COM calls and completions run on the WebView owner thread.
    unsafe {
        let Ok(profile) = view
            .webview()
            .cast::<ICoreWebView2_13>()?
            .Profile()?
            .cast::<ICoreWebView2Profile7>()
        else {
            for path in &settings.prefs.paths {
                settings
                    .errors
                    .insert(path.clone(), "Update WebView2".into());
            }
            return Ok(());
        };
        let active = Rc::new(RefCell::new(HashSet::new()));
        for path in &settings.prefs.paths {
            let dir = HSTRING::from(path.as_path());
            let target = profile.clone();
            let ids = active.clone();
            if let Err(e) = ProfileAddBrowserExtensionCompletedHandler::wait_for_async_operation(
                Box::new(move |h| target.AddBrowserExtension(&dir, &h).map_err(Into::into)),
                Box::new(move |r, ext| {
                    r?;
                    if let Some(ext) = ext {
                        let mut id = PWSTR::null();
                        ext.Id(&mut id)?;
                        ids.borrow_mut().insert(take_pwstr(id));
                    }
                    Ok(())
                }),
            ) {
                settings.errors.insert(path.clone(), e.to_string());
            }
        }
        // WebView2 also enumerates built-in extensions. Only manage IDs added here.
        let record = settings.file.with_file_name("extension-ids.json");
        let previous: HashSet<String> = if record.exists() {
            serde_json::from_slice(&fs::read(&record)?)?
        } else {
            Default::default()
        };
        if *active.borrow() == previous {
            return Ok(());
        }
        let retired: HashSet<_> = previous.difference(&active.borrow()).cloned().collect();
        let remove = Rc::new(RefCell::new(Vec::new()));
        let stale = remove.clone();
        let list_result = ProfileGetBrowserExtensionsCompletedHandler::wait_for_async_operation(
            Box::new(move |h| profile.GetBrowserExtensions(&h).map_err(Into::into)),
            Box::new(move |r, list| {
                r?;
                if let Some(list) = list {
                    let mut count = 0;
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let ext = list.GetValueAtIndex(i)?;
                        let mut id = PWSTR::null();
                        ext.Id(&mut id)?;
                        if retired.contains(&take_pwstr(id)) {
                            stale.borrow_mut().push(ext)
                        }
                    }
                }
                Ok(())
            }),
        );
        list_result.context("List WebView2 extensions")?;
        for ext in remove.take() {
            BrowserExtensionRemoveCompletedHandler::wait_for_async_operation(
                Box::new(move |h| ext.Remove(&h).map_err(Into::into)),
                Box::new(|r| r),
            )
            .context("Remove extension")?;
        }
        fs::write(record, serde_json::to_vec(&*active.borrow())?)?;
    }
    Ok(())
}

#[cfg(windows)]
fn block(view: &WebView, domains: &HashSet<String>) -> Result<()> {
    use webview2_com::{
        Microsoft::Web::WebView2::Win32::*, WebResourceRequestedEventHandler, take_pwstr,
    };
    use windows::core::{HSTRING, PWSTR};
    use wry::WebViewExtWindows;
    let domains = domains.clone();
    let env = view.environment();
    unsafe {
        let web = view.webview();
        web.AddWebResourceRequestedFilter(
            &HSTRING::from("*"),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        )?;
        let mut token = 0;
        web.add_WebResourceRequested(
            &WebResourceRequestedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut uri = PWSTR::null();
                    args.Request()?.Uri(&mut uri)?;
                    if let Ok(url) = take_pwstr(uri).parse::<wry::http::Uri>()
                        && let Some(mut host) = url.host()
                    {
                        loop {
                            if domains.contains(host) {
                                let res = env.CreateWebResourceResponse(
                                    None,
                                    403,
                                    &HSTRING::from("Blocked"),
                                    &HSTRING::new(),
                                )?;
                                args.SetResponse(&res)?;
                                break;
                            }
                            let Some((_, suffix)) = host.split_once('.') else {
                                break;
                            };
                            host = suffix;
                        }
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn block(view: &WebView, domains: &HashSet<String>) -> Result<()> {
    use objc2_foundation::{NSError, NSString};
    use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};
    use wry::WebViewExtMacOS;
    let manager = view.manager();
    let rules:Vec<_>=domains.iter().map(|host|json!({"trigger":{"url-filter":format!(r"^https?://([^/]+\.)?{}[/:]",host.replace('.',r"\."))},"action":{"type":"block"}})).collect();
    let rules = NSString::from_str(&serde_json::to_string(&rules)?);
    let id = NSString::from_str("SFX-Library-Ads");
    let mtm = objc2::MainThreadMarker::new().context("WebKit requires main thread")?;
    unsafe {
        let callback =
            block2::RcBlock::new(move |rule: *mut WKContentRuleList, error: *mut NSError| {
                if let Some(r) = rule.as_ref() {
                    manager.addContentRuleList(r);
                } else if let Some(e) = error.as_ref() {
                    eprintln!("WebKit content rules: {e:?}");
                }
            });
        let store = WKContentRuleListStore::defaultStore(mtm).context("Content rule store")?;
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&id),
            Some(&rules),
            Some(&callback),
        );
    }
    Ok(())
}

#[cfg(any(test, target_os = "macos"))]
fn content_scripts(path: &Path, m: &Value) -> Result<String> {
    let root = path.canonicalize()?;
    let mut out = String::new();
    for item in m["content_scripts"]
        .as_array()
        .context("Requires content_scripts")?
    {
        let files = |key: &str| -> Result<String> {
            let mut text = String::new();
            for file in item[key].as_array().into_iter().flatten() {
                let file = root
                    .join(file.as_str().context("File name")?)
                    .canonicalize()?;
                ensure!(
                    file.starts_with(&root)
                        && file.is_file()
                        && file.metadata()?.len() < 10_000_000,
                    "Invalid extension resource"
                );
                text.push_str(&fs::read_to_string(file)?);
                text.push('\n');
            }
            Ok(text)
        };
        let js = files("js")?;
        let css = serde_json::to_string(&files("css")?)?;
        let includes = item["matches"].as_array().context("matches")?;
        let excludes = item["exclude_matches"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let start = item["run_at"] == "document_start";
        out.push_str(&format!(r#"
    (()=>{{
      if(location.protocol!=='https:')return;
      const match=p=>{{
        if(p==='<all_urls>')return true;
        const parts=/^(\*|https):\/\/([^/]+)(\/.*)$/.exec(p);
        if(!parts)return false;
        const h=parts[2], host=location.hostname;
        if(!(h==='*'||host===h||(h.startsWith('*.')&&(host===h.slice(2)||host.endsWith(h.slice(1))))))return false;
        const glob=parts[3].split('*').map(x=>x.replace(/[.*+?^[object Object]()|[\]\\]/g,'\\$&')).join('.*');
        return new RegExp('^'+glob+'$').test(location.pathname+location.search);
      }};
      if(!{includes}.some(match)||{excludes}.some(match))return;
      const run=()=>{{
        const css={css};
        if(css){{const style=document.createElement('style');style.textContent=css;
           const add=()=>document.documentElement.append(style);
           if(document.documentElement)add();else addEventListener('DOMContentLoaded',add,{{once:true}});}}
        {js}
      }};
      if({start})run();else addEventListener('DOMContentLoaded',run,{{once:true}});
    }})();
    "#,includes=json!(includes),excludes=json!(excludes)));
    }
    ensure!(!out.is_empty(), "Missing scripts");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domain_only() {
        assert!(domain("foo.ads.com"));
        for s in ["*", "foo.com/", "foo.com$script", "a..b", "a.[]"] {
            assert!(!domain(s));
        }
    }
    #[test]
    fn restrict_script_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("ext");
        fs::create_dir(&dir).unwrap();
        fs::write(tmp.path().join("private.js"), "test").unwrap();
        let m = json!({"content_scripts":[{"matches":["https://*.test.com/*"],"js":["../private.js"]}]});
        assert!(content_scripts(&dir, &m).is_err());
        fs::write(dir.join("ok.js"), "window.works=true;").unwrap();
        let m = json!({"content_scripts":[{"matches":["https://*.test.com/*"],"js":["ok.js"]}]});
        assert!(content_scripts(&dir, &m).unwrap().contains("window.works"));
    }
}
