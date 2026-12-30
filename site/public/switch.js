// The phone section picker (public/switch.css): below 400 px, or when enlarged text leaves the three tabs too little
// room on the header row, the switch becomes the current section's name with a chevron, and the same three links open
// in a popover under it. Every page with the switch loads this file blocking, in the head, so the class below is on
// <html> before the first paint: without scripts it is never added and the page keeps its three tabs. No dependencies.
(() => {
  const html = document.documentElement
  html.classList.add("has-section-picker")

  // The fixed narrow boundary, and the header-row layout wider than which the desktop tabs always have room.
  const narrow = matchMedia("(max-width: 399.98px)")
  const headerRow = matchMedia("(max-width: 40rem)")
  if (narrow.matches) html.dataset.picker = "popover"
  let picker // the page's one section switch, once the page is parsed

  // Capture phase: while the popover is open, Escape, the arrow keys and Tab get first look, before the page behind it.
  document.addEventListener("keydown", (event) => {
    if (picker) picker.key(event)
  }, true)
  document.addEventListener("pointerdown", (event) => {
    if (picker) picker.outside(event)
  }, true)

  function setup() {
    const nav = document.querySelector(".section-switch")
    if (!nav) return
    const trigger = nav.querySelector(".section-switch__trigger")
    const menu = nav.querySelector(".section-switch__menu")
    const links = menu ? [...menu.querySelectorAll("a")] : []
    if (!trigger || !menu || links.length === 0) return
    const current = links.find((link) => link.getAttribute("aria-current") === "page") ?? links[0]
    const labels = links.map((link) => link.textContent.trim())
    let open = false
    let width = innerWidth
    let pickerOn = html.dataset.picker === "popover"
    let frame = 0
    let canvas

    // The three tabs' natural width at the current text size, measured without changing what is on screen: the
    // labels are measured at the tabs' own type (canvas measureText, the same font weight and family), and the gap,
    // frame, border and side padding come from the rem measures switch.css sets beside the tab rules. Nothing is
    // switched off or hidden to measure, so a focused trigger or link stays where it is.
    const tabsNeed = () => {
      const style = getComputedStyle(nav)
      const control = getComputedStyle(trigger)
      const rem = parseFloat(getComputedStyle(html).fontSize) || 16
      const metric = (name, fallback) => {
        const value = parseFloat(style.getPropertyValue(name))
        return (Number.isFinite(value) ? value : fallback) * rem
      }
      const size = metric("--sw-tab-font", 0.8125)
      canvas ??= document.createElement("canvas")
      const context = canvas.getContext("2d")
      let widest = 0
      if (context) {
        context.font = `${control.fontWeight} ${size}px ${control.fontFamily}`
        for (const label of labels) widest = Math.max(widest, context.measureText(label).width)
      } else {
        // (No canvas: read the links' own text, in the tabs' type or the popover's, and scale to the tabs' type.)
        const ratio = pickerOn ? size / (parseFloat(control.fontSize) || size) : 1
        for (const link of links) {
          const range = document.createRange()
          range.selectNodeContents(link)
          widest = Math.max(widest, range.getBoundingClientRect().width * ratio)
        }
      }
      return links.length * (widest + metric("--sw-tab-pad", 0) * 2) + metric("--sw-tab-gap", 0.125) * (links.length - 1) +
        (metric("--sw-tab-frame", 0.1875) + metric("--sw-tab-edge", 0.0625)) * 2
    }

    // The room the tabs have between the lockup and the right-hand control (the GitHub mark, or a button beside it
    // while a show plays), from the same custom properties that place them in switch.css; 12 px is the gap in
    // --sw-from there.
    const tabsRoom = () => {
      const style = getComputedStyle(nav)
      const lockup = parseFloat(style.getPropertyValue("--lockup-end")) || 77.8
      const right = parseFloat(style.getPropertyValue("--sw-right")) || 48
      return innerWidth - lockup - 12 - right
    }

    // The picker is on below 400 px, or on the header row when the tabs need more width than they have at the
    // current text size. data-picker="popover" is what switch.css keys the picker on; when the picker is off the
    // links are the tabs again, so the wrapper must not be inert.
    const sync = () => { menu.inert = pickerOn && !open }

    const applyFit = () => {
      frame = 0
      const fit = headerRow.matches && !narrow.matches && tabsNeed() > tabsRoom() + 0.5
      const next = narrow.matches || fit
      if (next === pickerOn) {
        sync()
        return
      }
      pickerOn = next
      if (next) {
        // (The closed popover must not fade out of the tabs when the picker first takes over: data-instant holds its
        // transitions off until the next open, which set(true) turns them back on.)
        nav.setAttribute("data-instant", "")
        html.dataset.picker = "popover"
      } else {
        delete html.dataset.picker
        set(false, false, true)
      }
      sync()
    }

    // One fit check per frame at most, however many things changed in it.
    const scheduleFit = () => {
      if (!frame) frame = requestAnimationFrame(applyFit)
    }

    // One state change for the markup and the ARIA: data-open drives the CSS, aria-expanded says it aloud.
    // `instant` turns transitions off for this change (a followed link, a resize, history); the next open turns
    // them back on. Closing keeps focus where the caller puts it, or on the trigger for Escape.
    const set = (next, focusTrigger = false, instant = false) => {
      if (instant) nav.setAttribute("data-instant", "")
      if (next !== open) {
        open = next
        if (next) {
          nav.removeAttribute("data-instant")
          nav.setAttribute("data-open", "")
        } else {
          nav.removeAttribute("data-open")
        }
        trigger.setAttribute("aria-expanded", String(next))
        sync()
      }
      if (focusTrigger) trigger.focus()
    }

    trigger.addEventListener("click", () => {
      if (!pickerOn) return
      set(!open)
    })

    // A link is a real link: the browser follows it now, with no preventDefault and no wait for the popover.
    // Closing at once keeps the old page's picture in the change (and the page kept for Back) closed.
    menu.addEventListener("click", (event) => {
      const link = event.target instanceof Element ? event.target.closest("a") : null
      if (link && open) set(false, false, true)
    })

    // Tabbing out of the popover closes it (to another control: relatedTarget is outside the nav). A blur to the
    // page (relatedTarget null, as Safari gives on a click) is left to the pointer and Tab handlers instead.
    nav.addEventListener("focusout", (event) => {
      const next = event.relatedTarget
      if (open && next instanceof Node && !nav.contains(next)) set(false)
    })

    narrow.addEventListener("change", () => {
      set(false, false, true)
      scheduleFit()
    })
    headerRow.addEventListener("change", scheduleFit)

    // Only a change of width closes it (a phone's address bar showing or hiding fires resize with the width
    // unchanged; the popover stays open there). The room can change with it, so fit again.
    addEventListener("resize", () => {
      if (innerWidth === width) return
      width = innerWidth
      if (open) set(false, false, true)
      scheduleFit()
    }, { passive: true })

    // Text size can change without a resize: the root's style or class, a stylesheet added or removed (an injected
    // style setting html { font-size }), a root box that changes size, or a web font arriving. Each re-checks the fit.
    new MutationObserver(scheduleFit).observe(html, { attributes: true, attributeFilter: ["style", "class"] })
    const restyle = (records) => {
      for (const record of records) {
        for (const node of [...record.addedNodes, ...record.removedNodes]) {
          if (node.nodeType === 1 && (node.tagName === "STYLE" || node.tagName === "LINK")) return scheduleFit()
        }
      }
    }
    new MutationObserver(restyle).observe(document.head, { childList: true })
    if (document.body) new MutationObserver(restyle).observe(document.body, { childList: true })
    if (typeof ResizeObserver === "function") new ResizeObserver(scheduleFit).observe(html)
    document.fonts?.ready.then(scheduleFit)
    document.fonts?.addEventListener?.("loadingdone", scheduleFit)
    addEventListener("load", scheduleFit, { once: true })

    // Back and forward: a page restored from the back/forward cache, or a same-page history step, starts closed.
    addEventListener("pageshow", (event) => {
      if (event.persisted) set(false, false, true)
    })
    addEventListener("popstate", () => set(false, false, true))

    // The demos that hide the header close the popover with it, so it is not waiting open when the header returns:
    // Annotate's recorder takes the switch's place (shell.css). The shell's phase can also change the room the tabs
    // have: Dictation's mute button beside the GitHub mark while the show plays, and Meetings' call fading the
    // header out until the page is idle again. Both re-check the fit.
    const recorder = document.getElementById("recorder")
    if (recorder) {
      new MutationObserver(() => {
        if (!recorder.hidden) set(false, false, true)
      }).observe(recorder, { attributes: true, attributeFilter: ["hidden"] })
      if (!recorder.hidden) set(false, false, true)
    }
    const shell = document.querySelector("main.page")
    if (shell) {
      new MutationObserver(() => {
        if (shell.id === "page" && shell.dataset.phase && shell.dataset.phase !== "idle") set(false, false, true)
        scheduleFit()
      }).observe(shell, { attributes: true, attributeFilter: ["data-phase", "class"] })
    }

    applyFit()
    picker = {
      key(event) {
        if (event.key === "Escape" && open) {
          event.preventDefault()
          event.stopPropagation()
          event.stopImmediatePropagation()
          set(false, true)
          return
        }
        // WebKit can move Tab or Shift+Tab out of the header to BODY with relatedTarget null, which focusout cannot
        // tell from a pointer blur. Once the browser has moved focus, close if it left the nav; focus that moved
        // between the trigger and the links keeps the popover open.
        if (event.key === "Tab" && open) {
          setTimeout(() => {
            if (open && !nav.contains(document.activeElement)) set(false)
          }, 0)
        }
        if (!pickerOn || event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey) return
        const key = event.key
        if (key !== "ArrowDown" && key !== "ArrowUp" && key !== "Home" && key !== "End") return
        const at = document.activeElement
        if (at === trigger) {
          // ArrowDown or ArrowUp on the trigger opens the popover with the current section focused; Home and End go
          // to the first and the last.
          event.preventDefault()
          event.stopPropagation()
          set(true)
          ;(key === "Home" ? links[0] : key === "End" ? links[links.length - 1] : current).focus()
        } else if (open && menu.contains(at)) {
          const index = links.indexOf(at)
          if (index < 0) return
          event.preventDefault()
          event.stopPropagation()
          const to = key === "Home" ? 0 : key === "End" ? links.length - 1
            : key === "ArrowDown" ? (index + 1) % links.length : (index + links.length - 1) % links.length
          links[to].focus()
        }
      },
      outside(event) {
        if (open && event.target instanceof Node && !nav.contains(event.target)) set(false)
      },
    }
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", setup, { once: true })
  else setup()
})()
