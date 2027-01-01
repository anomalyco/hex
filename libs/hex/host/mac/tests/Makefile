# Run from the workspace root. Cache sanitizer objects separately from Blood's
# production objects, tracking the actual transitive headers read by clang.
mac := libs/hex/host/mac
vendor := libs/hex/host/vendor/transcribe
tiny := libs/hex/host/vendor/tinyasr
cache := .blood/host-tests
objects := $(addprefix $(cache)/,host_mac_tests.o asr_shim.o asr_tiny.o transcribe_parakeet_hooks.o blood_parakeet_dec.o blood_parakeet_sme2.o)
dsp_dylib := .build/libhex_dsp.dylib
parity_objects := $(addprefix $(cache)/,parity_host_tests.o runtime_mac.o shot_editor_mac.o annot_media_mac.o)
san := -fsanitize=address,undefined -fno-sanitize-recover=all
flags := -fobjc-arc -O1 -g $(san) -Wall -Wextra -Werror -I$(mac) -I$(vendor)/include -I$(tiny)/include -MMD -MP
glass := $(mac)/hex_glass_kit.h $(mac)/hex_glass_panes.h $(mac)/hex_glass_tokens.h $(mac)/hex_overlay_sharing.h
shot_headers := $(addprefix $(mac)/shot_editor_,types.h arrow.h render.h toolbar.h bottom.h sidebar.h popups.h glass.h text.h input.h)
ch_headers := $(addprefix $(mac)/capture_history_,types.h media.h draw.h inspector.h sheets.h input.h)
archives := $(addprefix $(vendor)/lib/lib,transcribe.a ggml.a ggml-cpu.a ggml-metal.a ggml-base.a) $(tiny)/lib/libtinyasr.a

.PHONY: test
test: $(cache)/host_mac_tests $(cache)/parity_host_tests $(cache)/ax_url_tests $(cache)/glass_kit_tests $(cache)/shot_editor_tests $(cache)/capture_history_tests $(cache)/picker_options_tests $(cache)/rec_hud_tests $(cache)/rec_hud_placement_tests $(cache)/annot_overlay_tests $(cache)/meeting_capsule_tests $(cache)/slack_speakers_tests $(cache)/paste_picker_tests $(cache)/thumb_stack_tests $(cache)/thumb_display_tests $(cache)/shot_pin_tests $(cache)/rec_editor_tests $(cache)/download_host_tests $(cache)/updater_host_tests $(cache)/perf_host_tests $(cache)/tis_mac_tests $(cache)/jsc_host_tests $(cache)/playback_media_tests $(cache)/screen_ocr_tests $(cache)/screen_rec_tests $(cache)/rec_export_tests $(cache)/screen_capture_tests $(cache)/symbolic_hotkeys_tests
	@test -f $(dsp_dylib) || ./scripts/build.sh --cdylib --fast
	BLOOD_HEX_DSP_DYLIB=$(dsp_dylib) BLOOD_HEX_DECODER=blood-i8 $(cache)/host_mac_tests
	BLOOD_HEX_DSP_DYLIB=$(dsp_dylib) BLOOD_HEX_DECODER=blood-i8 BLOOD_HEX_NO_SME2=1 $(cache)/host_mac_tests
	$(cache)/parity_host_tests
	$(cache)/ax_url_tests
	$(cache)/glass_kit_tests
	$(cache)/shot_editor_tests
	$(cache)/capture_history_tests
	$(cache)/picker_options_tests
	$(cache)/rec_hud_tests
	$(cache)/rec_hud_placement_tests
	$(cache)/annot_overlay_tests
	$(cache)/meeting_capsule_tests
	$(cache)/slack_speakers_tests
	$(cache)/paste_picker_tests
	$(cache)/thumb_stack_tests
	$(cache)/thumb_display_tests
	$(cache)/shot_pin_tests
	$(cache)/rec_editor_tests
	$(cache)/download_host_tests
	$(cache)/updater_host_tests
	$(cache)/perf_host_tests
	$(cache)/tis_mac_tests
	$(cache)/jsc_host_tests
	$(cache)/playback_media_tests
	$(cache)/screen_ocr_tests
	$(cache)/screen_rec_tests
	$(cache)/rec_export_tests
	$(cache)/screen_capture_tests
	$(cache)/symbolic_hotkeys_tests

$(cache)/host_mac_tests: $(objects) $(archives)
	clang $(san) $^ -lc++ -lz -framework Accelerate -framework Foundation -framework Metal -framework CoreML -o $@

$(cache)/parity_host_tests: $(parity_objects)
	clang $(san) $^ -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreMedia -framework CoreText -framework CoreVideo -framework Foundation -framework ImageIO -framework QuartzCore -framework UniformTypeIdentifiers -o $@

$(cache)/glass_kit_tests: $(mac)/tests/glass_kit_tests.m $(mac)/tests/hud_glass_tests.h $(mac)/tests/picker_ocr_tests.h $(mac)/tests/overlay_sharing_tests.h $(mac)/overlay_sharing_mac.m $(mac)/hud_glass_mac.m $(mac)/rec_hud_mac.m $(mac)/rec_hud_view_mac.m $(mac)/rec_hud_view.h $(mac)/rec_hud_menus.h $(mac)/rec_hud_views.h $(mac)/rec_hud_placement.h $(mac)/shot_editor_mac.m $(shot_headers) $(mac)/screen_picker_toolbar.h $(mac)/screen_picker_reticle.h $(mac)/screen_picker_geom.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_PARITY_SNAPSHOT $(mac)/tests/glass_kit_tests.m $(mac)/rec_hud_view_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreImage -framework ImageIO -framework UniformTypeIdentifiers -framework CoreText -framework Foundation -framework QuartzCore -o $@

$(cache)/shot_editor_tests: $(mac)/tests/shot_editor_tests.m $(mac)/shot_editor_mac.m $(shot_headers) $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_PARITY_SNAPSHOT $(mac)/tests/shot_editor_tests.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreImage -framework ImageIO -framework UniformTypeIdentifiers -framework CoreText -framework Foundation -framework QuartzCore -o $@

$(cache)/capture_history_tests: $(mac)/tests/capture_history_tests.m $(mac)/capture_history_mac.m $(ch_headers) $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_PARITY_SNAPSHOT $(mac)/tests/capture_history_tests.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreImage -framework CoreMedia -framework CoreText -framework Foundation -framework ImageIO -framework QuartzCore -framework UniformTypeIdentifiers -o $@

$(cache)/picker_options_tests: $(mac)/tests/picker_options_tests.m $(mac)/screen_picker_geom.h $(mac)/screen_picker_options.h $(mac)/screen_picker_toolbar.h $(mac)/screen_picker_reticle.h $(mac)/screen_capture_frame.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/picker_options_tests.m -framework AppKit -framework CoreGraphics -framework CoreText -framework Foundation -framework ImageIO -framework QuartzCore -o $@

$(cache)/rec_hud_tests: $(mac)/tests/rec_hud_tests.m $(mac)/rec_hud_mac.m $(mac)/rec_hud_view_mac.m $(mac)/rec_hud_view.h $(mac)/rec_hud_menus.h $(mac)/rec_hud_views.h $(mac)/rec_hud_placement.h $(mac)/cam_pip_mac.m $(mac)/cam_track_writer.h $(mac)/rec_layer_types.h $(mac)/rec_partial_path.h $(mac)/overlay_sharing_mac.m $(mac)/screen_picker_geom.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_PARITY_SNAPSHOT $(mac)/tests/rec_hud_tests.m $(mac)/rec_hud_view_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreMedia -framework CoreText -framework CoreVideo -framework Foundation -framework QuartzCore -o $@

$(cache)/rec_hud_placement_tests: $(mac)/tests/rec_hud_placement_tests.m $(mac)/rec_hud_placement.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/rec_hud_placement_tests.m -framework CoreGraphics -o $@

$(cache)/annot_overlay_tests: $(mac)/tests/annot_overlay_tests.m $(mac)/tests/annot_capsule_tests.h $(mac)/tests/annot_motion_tests.h $(mac)/tests/annot_rim_tests.h $(mac)/tests/annot_cursor_tests.h shaders/hex_hud.metal $(mac)/hex_glass_rim_mac.m $(mac)/overlay_sharing_mac.m $(mac)/hex_glass_rim.h $(mac)/hex_glass_rim_motion.h $(mac)/annot_overlay_mac.m $(mac)/annot_overlay_canvas.h $(mac)/annot_overlay_capsule.h $(mac)/annot_capsule_view.h $(mac)/annot_capsule_paint.h $(mac)/annot_always_popover.h $(mac)/annot_capsule_shell.h $(mac)/annot_capsule_draw.h $(mac)/annot_capsule_blur.h $(mac)/annot_capsule_anim.h $(mac)/annot_send_picker.h $(mac)/annot_style.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/annot_overlay_tests.m $(mac)/hex_glass_rim_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework CoreGraphics -framework CoreText -framework Foundation -framework ImageIO -framework Metal -framework QuartzCore -o $@

$(cache)/meeting_capsule_tests: $(mac)/tests/meeting_capsule_tests.m $(mac)/meeting_capsule_mac.m $(mac)/meeting_capsule_input_mac.m $(mac)/meeting_capsule_internal.h $(mac)/meeting_capsule_views.h $(mac)/meeting_capsule_paint.h $(mac)/meeting_capsule_motion.h $(mac)/meeting_capsule_anim.h $(mac)/annot_capsule_anim.h $(mac)/hex_glass_rim_mac.m $(mac)/overlay_sharing_mac.m $(mac)/hex_glass_rim.h $(mac)/hex_glass_rim_motion.h shaders/hex_hud.metal $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/meeting_capsule_tests.m $(mac)/meeting_capsule_input_mac.m $(mac)/hex_glass_rim_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework CoreGraphics -framework CoreText -framework Foundation -framework Metal -framework QuartzCore -o $@

$(cache)/ax_url_tests: $(mac)/tests/ax_url_tests.m $(mac)/ax_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) $(mac)/tests/ax_url_tests.m -framework ApplicationServices -framework Carbon -framework Foundation -o $@

$(cache)/playback_media_tests: $(mac)/tests/playback_media_tests.m $(mac)/playback_mac.m $(mac)/audio_processes.h $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/playback_media_tests.m -framework AppKit -framework AudioToolbox -framework CoreAudio -framework Foundation -o $@

$(cache)/rec_export_tests: $(mac)/tests/rec_export_tests.m $(mac)/tests/rec_export_layers_tests.h $(mac)/rec_editor_media.h $(mac)/rec_editor_effects.h $(mac)/rec_editor_layers.h $(mac)/rec_partial_path.h $(mac)/cam_pip_mac.m $(mac)/cam_track_writer.h $(mac)/rec_layer_types.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/rec_export_tests.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreMedia -framework CoreText -framework CoreVideo -framework Foundation -framework QuartzCore -o $@

$(cache)/slack_speakers_tests: $(mac)/tests/slack_speakers_tests.m $(mac)/slack_speakers_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) $(mac)/tests/slack_speakers_tests.m -framework AppKit -framework ApplicationServices -framework Foundation -o $@

$(cache)/screen_ocr_tests: $(mac)/tests/screen_ocr_tests.m $(mac)/screen_ocr_mac.m $(mac)/screen_ocr_mac.h $(mac)/screen_picker_geom.h $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/screen_ocr_tests.m -framework AppKit -framework CoreGraphics -framework CoreML -framework CoreText -framework Foundation -framework ImageIO -framework Vision -o $@

$(cache)/paste_picker_tests: $(mac)/tests/paste_picker_tests.m $(mac)/paste_picker_mac.m $(mac)/paste_picker_glass.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/paste_picker_tests.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreMedia -framework CoreText -framework Foundation -framework QuartzCore -o $@

$(cache)/thumb_stack_tests: $(mac)/tests/thumb_stack_tests.m $(mac)/thumb_stack_mac.m $(mac)/thumb_stack_card_mac.m $(mac)/thumb_stack_card.h $(mac)/thumb_stack_geom.h $(mac)/thumb_stack_views.h $(mac)/thumb_stack_display.h $(mac)/thumb_stack_flight.h $(mac)/overlay_sharing_mac.m $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/thumb_stack_tests.m $(mac)/thumb_stack_card_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreImage -framework CoreMedia -framework CoreText -framework Foundation -framework ImageIO -framework QuartzCore -o $@

$(cache)/thumb_display_tests: $(mac)/tests/thumb_display_tests.m $(mac)/thumb_stack_mac.m $(mac)/thumb_stack_card_mac.m $(mac)/thumb_stack_card.h $(mac)/thumb_stack_geom.h $(mac)/thumb_stack_views.h $(mac)/thumb_stack_display.h $(mac)/thumb_stack_flight.h $(mac)/overlay_sharing_mac.m $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/thumb_display_tests.m $(mac)/thumb_stack_card_mac.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreImage -framework CoreMedia -framework CoreText -framework Foundation -framework ImageIO -framework QuartzCore -o $@

$(cache)/shot_pin_tests: $(mac)/tests/shot_pin_tests.m $(mac)/shot_pin_mac.m $(mac)/overlay_sharing_mac.m $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/shot_pin_tests.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework CoreGraphics -framework CoreText -framework Foundation -framework QuartzCore -o $@

$(cache)/rec_editor_tests: $(mac)/tests/rec_editor_tests.m $(mac)/tests/rec_editor_v4_tests.h $(mac)/rec_editor_chrome.h $(mac)/rec_editor_mac.m $(mac)/rec_editor_input.h $(mac)/rec_editor_snapshot.h $(mac)/rec_editor_abi.h $(mac)/rec_editor_player.h $(mac)/rec_editor_media.h $(mac)/rec_editor_effects.h $(mac)/rec_editor_layers.h $(mac)/rec_partial_path.h $(mac)/rec_editor_popups.h $(mac)/rec_editor_send.h $(mac)/rec_editor_views.h $(glass) $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/rec_editor_tests.m -framework AppKit -framework AVFoundation -framework CoreGraphics -framework CoreMedia -framework CoreText -framework CoreVideo -framework Foundation -framework QuartzCore -framework UniformTypeIdentifiers -o $@

$(cache)/download_host_tests: $(mac)/tests/download_host_tests.m $(mac)/download_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_TEST_ALLOW_LOOPBACK_HTTP $(mac)/tests/download_host_tests.m $(mac)/download_mac.m -framework Foundation -o $@

$(cache)/updater_host_tests: $(mac)/tests/updater_host_tests.m $(mac)/runtime_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/updater_host_tests.m $(mac)/runtime_mac.m -framework AppKit -framework Foundation -framework ServiceManagement -o $@

$(cache)/jsc_host_tests: $(mac)/tests/jsc_host_tests.m $(mac)/jsc_mac.m $(mac)/jsc_runtime_js.h $(mac)/jsc_trust_io.h $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/jsc_host_tests.m $(mac)/jsc_mac.m -framework Foundation -framework JavaScriptCore -o $@

$(cache)/screen_rec_tests: $(mac)/tests/screen_rec_tests.m $(mac)/tests/screen_rec_layers_tests.h $(mac)/tests/rec_area_frame_tests.h $(mac)/screen_rec_mac.m $(mac)/rec_area_frame.h $(mac)/screen_rec_audio_level.h $(mac)/screen_rec_stream.h $(mac)/screen_rec_effects.h $(mac)/rec_layer_types.h $(mac)/rec_partial_path.h $(mac)/screen_self_filter.h $(mac)/overlay_sharing_mac.m $(mac)/hex_host.h $(glass) | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/screen_rec_tests.m $(mac)/overlay_sharing_mac.m -framework AppKit -framework AVFoundation -framework Carbon -framework CoreAudio -framework CoreGraphics -framework CoreMedia -framework CoreVideo -framework Foundation -framework ScreenCaptureKit -o $@

$(cache)/symbolic_hotkeys_tests: $(mac)/tests/symbolic_hotkeys_tests.m $(mac)/symbolic_hotkeys_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 -DHEX_SHK_TEST_ONLY $(mac)/tests/symbolic_hotkeys_tests.m -framework Foundation -o $@

$(cache)/perf_host_tests: $(mac)/tests/perf_host_tests.m $(mac)/hotkey_mac.m $(mac)/tis_mac.m $(mac)/tis_mac.h $(mac)/cleanup_mac.m $(mac)/audio_mac.m $(mac)/audio_processes.h $(mac)/screen_rec_mac.m $(mac)/hex_host.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/perf_host_tests.m $(mac)/tis_mac.m -framework AVFoundation -framework ApplicationServices -framework AudioToolbox -framework Carbon -framework CoreAudio -framework CoreML -framework Foundation -framework IOKit -o $@

$(cache)/tis_mac_tests: $(mac)/tests/tis_mac_tests.m $(mac)/tis_mac.m $(mac)/tis_mac.h $(mac)/audio_processes.h | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/tis_mac_tests.m -framework Carbon -framework CoreAudio -framework CoreGraphics -framework Foundation -o $@

$(cache)/screen_capture_tests: $(mac)/tests/screen_capture_tests.m $(mac)/screen_capture_mac.m $(mac)/screen_capture_frame.h $(mac)/screen_ocr_mac.h $(mac)/screen_picker_geom.h $(mac)/screen_self_filter.h $(mac)/hex_host.h $(cache)/runtime_mac.o | $(cache)
	clang $(flags) -mmacosx-version-min=15.0 $(mac)/tests/screen_capture_tests.m $(cache)/runtime_mac.o -framework AppKit -framework CoreGraphics -framework Foundation -framework ImageIO -framework ScreenCaptureKit -framework ServiceManagement -framework UniformTypeIdentifiers -framework Vision -o $@

$(objects) $(parity_objects): $(mac)/tests/Makefile | $(cache)
$(cache)/parity_host_tests.o: $(mac)/tests/parity_host_tests.m
	clang $(flags) -mmacosx-version-min=15.0 -c $< -o $@

$(cache)/%.o: $(mac)/%.m
	clang $(flags) -mmacosx-version-min=15.0 -c $< -o $@
$(cache)/host_mac_tests.o: $(mac)/tests/host_mac_tests.m
	clang $(flags) -c $< -o $@

$(cache)/asr_shim.o: libs/hex/host/asr_shim.c
	clang $(flags) -c $< -o $@

$(cache)/asr_tiny.o: libs/hex/host/asr_tiny.c
	clang $(flags) -c $< -o $@

$(cache)/%.o: $(mac)/%.c
	clang $(flags) -c $< -o $@

$(cache):
	mkdir -p $@

-include $(objects:.o=.d) $(parity_objects:.o=.d)
