// Append to gpui-rs/crates/zn-ui-tests/tests/headless_visual_showcase.rs on an
// evidence-only branch. Available on both feature and test-only baseline trees.
// Run this one ignored test using the same optimized (release) runner/build.
// Compare resulting PNGs and raw measured gesture timings, do not put pictures in repo.
// This supplemental harness has not yet been compiled or executed.
#[test]
#[ignore]
fn capture_pdf_selection_popup_plugin_actions() {
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    use serde_json::json;
    use zn_test_fixtures::{
        EnvIsolationGuard, TempLibraryFixture, find_repo_demo_pdf, seed_keys,
    };
    use zn_ui_reader::ReaderView;
    use zn_wasm_runtime::mock_reader_popup::{PLUGIN_ID, component};

    use zn_wasm_runtime::dispatch_reader_import;

    let out_dir = std::env::var("ZN_SHOT_DIR")
        .map(PathBuf::from)
        .expect("set ZN_SHOT_DIR");
    let name = std::env::var("ZN_POPUP_EVIDENCE_LABEL").unwrap_or("candidate".into());
    std::fs::create_dir_all(&out_dir).expect("evidence folder");

    for (theme, mode) in [("light", ThemeMode::Light), ("dark", ThemeMode::Dark)] {
        let fixture = TempLibraryFixture::seeded("popup-evidence").expect("fixture");
        let _env = EnvIsolationGuard::enter(Some(&fixture));
        let mut cx = HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            Arc::new(ZincAssets::discover()),
            || gpui_platform::current_headless_renderer(),
        );
        cx.allow_parking();
        cx.update(|app| register_bundled_fonts(app));
        let mut app_state = AppState::open(
            Some(fixture.db_path_str().unwrap().to_owned()), false,
        ).expect("demo fixture");
        app_state.theme_mode = mode;
        let tokens = app_state.build_theme_tokens();
        cx.update(|app| app.set_global(tokens));
        let state = cx.update(|app| app.new(|_| app_state));
        let state_for_reader = state.clone();
        let pdf = find_repo_demo_pdf().map(|p| p.to_string_lossy().into_owned());
        let att = seed_keys::ATT_LANCET_PDF;
        let window = cx.open_window(size(px(1300.), px(900.)), move |_, app| {
            app.new(|cx| ReaderView::new(att.into(), "Sample Article".into(), pdf, state_for_reader, cx))
        }).expect("open reader window");
        let win: AnyWindowHandle = window.into();
        for _ in 0..100 {
            cx.run_until_parked();
            let ready = cx.update_window(win, |reader, _, app| {
                reader.downcast::<ReaderView>().expect("reader view").read(app).is_ready_for_test()
            }).expect("live window");
            if ready {
                break;
            }
            cx.advance_clock(Duration::from_millis(100));
        }
        cx.update_window(win, |reader, _, app| {
            reader.downcast::<ReaderView>().expect("reader view").update(app, |v, cx| {
                assert!(v.is_ready_for_test(), "demo PDF ready");
                v.set_reading_view(false, cx);
                v.set_sidebar_open_for_test(false, cx);
            });
        }).expect("reader display");
        let path = fixture.dir.join("popup-probe");
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("plugin.wasm"), component().expect("WIT component")).unwrap();
        std::fs::write(path.join("manifest.json"), json!({
            "manifest_version": 1, "id": PLUGIN_ID, "name": "Popup Probe", "version": "0.1.0",
            "zinc":{"api_version":"0.1"},
            "main":{"wasm":"plugin.wasm","world":"plugin-reader","language":"rust"},
            "activation_events":["onStartup"],
            "permissions":{"capabilities":["reader.ui","reader.read"]}
        }).to_string()).unwrap();
        cx.update(|app| state.update(app, |st,cx| {
            st.open_attachment_tab(att, "Sample Article", seed_keys::ITEM_LANCET, cx);
            st.sync_plugin_reader_state();
            st.approve_plugin_install(&path,&["reader.ui".into(),"reader.read".into()],cx)
                .expect("install mock probe");
        }));
        let draw = |cx: &mut HeadlessAppContext| {
            cx.run_until_parked();
            let _ = cx.update_window(win, |_,window,app| {
                window.refresh();
                let clear = window.draw(app);
                clear.clear(app);
            });
            cx.run_until_parked();
        };
        for _ in 0..100 {
            draw(&mut cx);
            if cx.update(|app|state.read(app).plugins.plugins.iter()
                .any(|p| p.id==PLUGIN_ID && p.enabled)) { break; }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(cx.update(|app|state.read(app).plugins.plugins.iter()
            .any(|p|p.id==PLUGIN_ID&&p.enabled)),"probe enabled");
        draw(&mut cx);
        let page = cx.update_window(win, |reader,_,app| {
            reader.downcast::<ReaderView>().expect("reader view").read(app)
                .page_bounds_for_test(0).expect("first PDF page")
        }).expect("live window");
        let pos = |x:f32,y:f32|point(page.left()+page.size.width*x,page.top()+page.size.height*y);
        let (a,b)=(pos(0.145,0.095),pos(0.255,0.095));
        let send=|cx:&mut HeadlessAppContext,event:PlatformInput|{
            cx.update_window(win, |_,window,app|window.dispatch_event(event,app)).unwrap();
            draw(cx);
        };
        let down=|p|PlatformInput::MouseDown(MouseDownEvent{
            position:p,button:MouseButton::Left,modifiers:Modifiers::default(),click_count:1,first_mouse:false,
        });
        let moving=|p|PlatformInput::MouseMove(MouseMoveEvent{
            position:p,pressed_button:Some(MouseButton::Left),modifiers:Modifiers::default(),
        });
        let up=|p|PlatformInput::MouseUp(MouseUpEvent{
            position:p,button:MouseButton::Left,modifiers:Modifiers::default(),click_count:1,
        });

        // Confirm the PDF is actually selected, not merely displayed. This is the
        // same public reader import as the passing native regression.
        let host = cx.update(|app| state.read(app).plugin_reader_host()).expect("reader host");
        let selection = || dispatch_reader_import(
            &host, "reader-probe", "get-selection", &[json!(att)],
            &|cap| cap == "reader.read",
        ).expect("reader selection").expect("reader import");
        let mut timings = Vec::new();
        for _ in 0..6 {
            // Select the same short text afresh, discard first timing as warmup.
            let start=std::time::Instant::now();
            send(&mut cx,down(a));
            send(&mut cx,moving(b));
            send(&mut cx,up(b));
            timings.push(start.elapsed().as_secs_f64()*1000.);
            assert_eq!(selection()["text"], "Deep learning", "real completed selection");
            // Wait for async component to mount and redraw; this is intentionally outside
            // synchronous selection measurements.
            for _ in 0..10 {
                draw(&mut cx);
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        println!("{name}/{theme} gesture dispatch+draw milliseconds (5 after warmup): {:?}", &timings[1..]);
        draw_and_save(&mut cx,win,&out_dir.join(format!("{name}-{theme}-selection.png")));
        // Demonstrate the action strip appearing only after a completed drag. These
        // frames are intentionally outside the timing loop.
        let frame_dir=out_dir.join(format!("{name}-{theme}-frames"));
        send(&mut cx,down(a));
        draw_and_save(&mut cx,win,&frame_dir.join("frame-00.png"));
        send(&mut cx,moving(pos(0.20,0.095)));
        draw_and_save(&mut cx,win,&frame_dir.join("frame-01.png"));
        send(&mut cx,moving(b));
        draw_and_save(&mut cx,win,&frame_dir.join("frame-02.png"));
        send(&mut cx,up(b));
        for frame in 3..9 {
            draw(&mut cx);
            std::thread::sleep(Duration::from_millis(40));
            draw_and_save(&mut cx,win,&frame_dir.join(format!("frame-{frame:02}.png")));
        }
        assert_eq!(selection()["text"], "Deep learning");
    }
}
