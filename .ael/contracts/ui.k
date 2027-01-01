import ael
import ael.ref
import ext

ext.PermanentRequirement("FP-UI-001") {
    title = "Screen skeleton"
    statement = "The player keeps one navigation row at the top, a work area, and a playback bar at the bottom, and the width decides whether panes or tabs show the screens."
    description = """The page itself does not scroll. On a wide screen the add-target dock stands beside the library and lists the same destination, in the same order and with the same marks, as the Up next tab.
On a narrow screen the tabs switch the screens that do not fit as panes. Tabs and pane columns switch at the same width."""
}

ext.PermanentRequirement("FP-UI-002") {
    title = "Required display and actions"
    statement = "Each screen state shows the items and actions that state needs, and a gate observes them through ARIA roles, accessible names and landmarks."
    description = """Library shows the tracks, search and the add action. Track details show the title, artist and a way to edit tags. The tag editor shows the draft, the changes to save and Save. Up next shows the playing order.
Play, pause and next stay on the playback bar. A symbol-only control has an accessible name. Observation does not depend on a UI framework, a store or a CSS class."""
}

ext.PermanentRequirement("FP-UI-003") {
    title = "Control size follows input kind"
    statement = "The primary pointer chooses the control size, and the user may override that choice."
    description = """A mouse uses 28px controls and 40px list rows. Touch uses 44px controls and 48px list rows. The ⋮ menu offers Automatic, For mouse and For touch.
The sizes live in rem, so enlarged text enlarges them. Screen width does not choose the size."""
}

ext.PermanentRequirement("FP-UI-004") {
    title = "Language"
    statement = "The player speaks English, Japanese and Indonesian, drops a region subtag, treats in as Indonesian, and saves the chosen language through the native locale commands."
    description = """An unsupported language falls back to English. The ⋯ menu cycles the language. get_locale reads the saved choice and set_locale stores it.
A missing or failed stored value keeps a usable language on screen."""
}

ext.PermanentRequirement("FP-UI-005") {
    title = "Error display"
    statement = "A failed save keeps the last successful setting, a boundary failure shows an alert with retry, and a scan that cannot save still keeps the tracks it read."
    description = """The user can retry the failed action. A scan persistence warning does not empty the library of readable tracks."""
}

ext.PermanentRequirement("FP-UI-006") {
    title = "Safe area, enlarged text and density"
    statement = "Controls stay clear of system bars and cutouts, 200% text does not clip or make a control unreachable, and every implementation meets the JSON density limits."
    description = """The density limits live in the UI density JSON that follows ui-density.schema.json. A gate measures bounding boxes, elementFromPoint and visible rows.
The only texts that may truncate are the ones named in that JSON, and each of those still has its full text in an accessible name, a tooltip or the detail."""
}

ael.Component("webview_ui") {
    title = "WebView UI"
    statement = "Shows the library, playback and editors, and sends the user's actions to the native player."
    satisfies = [
        ref.requirement("FP-UI-001"), ref.requirement("FP-UI-002"), ref.requirement("FP-UI-003")
        ref.requirement("FP-UI-004"), ref.requirement("FP-UI-005"), ref.requirement("FP-UI-006")
    ]
}

ael.Operation(ref.component("webview_ui"), "choose_control_size") {
    title = "Choose control size"
    statement = "The primary pointer selects the control size unless the user overrides it in the ⋮ menu."
    errors = {
        unreadable_preference = "An absent, unknown or unreadable stored preference follows the pointer."
        unwritable_preference = "The choice applies to the current screen even when it cannot be stored."
    }
}

ael.Operation(ref.component("webview_ui"), "schedule_observation") {
    title = "Schedule playback observation"
    statement = "Selects how often the UI polls playback from its visibility and the playback state."
    description = """A hidden UI neither polls nor ticks.
While playing, it polls every 2 seconds and ticks every second.
While paused, idle or failed, it polls every 5 seconds without ticks.
While starting, stalled, disconnected, auditioning or waiting for a skip, it polls every 500 ms without ticks."""
}

ael.Operation(ref.component("webview_ui"), "pause_webview_timers") {
    title = "Pause WebView timers"
    statement = "Android pauses WebView timers when the activity stops and resumes them when it starts."
}

ael.Operation(ref.component("webview_ui"), "choose_locale") {
    title = "Choose language"
    statement = "Reads the saved language at start and stores a later choice from the menu."
    errors = {
        unreadable_locale = "A missing, unknown or unreadable stored language follows the platform language, then English."
        unwritable_locale = "The chosen language stays on screen even when it cannot be stored, and the failure is reported."
    }
}

ael.Decision("control_size_follows_input_kind") {
    title = "Control size follows input kind"
    statement = "The kind of primary pointer, not the screen width, selects between a mouse size and a touch size."
    description = """The mouse size has 28px controls and 40px rows. The touch size has 44px controls and 48px rows.
The mouse size exceeds the 24px minimum of WCAG 2.5.8 and does not meet the 44px of 2.5.5. The touch size meets both.
A touch-screen PC usually reports a fine primary pointer, so it gets the mouse size until the user picks the touch size in the ⋮ menu."""
    rationale = """One 44px size for every input pushed the Library list on desktop to 53% of the viewport height and left six visible rows.
Android keeps the same screen with the touch size, so there is no second layout to maintain."""
    governs = [
        ref.requirement("FP-UI-003")
        ref.component("webview_ui").operation("choose_control_size")
    ]
    rejected_alternatives = {
        keep_44px_everywhere = "Recomposing the screen moved the narrow Library list from 544px to 116px, but desktop rows and toolbars stayed large and a DJ mode with many controls would not fit."
        choose_by_width = "A narrow desktop window would get touch controls and a wide tablet would get mouse controls."
        separate_android_screen = "The two layouts would differ only in size, but each would need its own design and tests."
    }
}

ael.Decision("ui_contract_is_framework_independent") {
    title = "UI contract is framework independent"
    statement = "The UI requirements and the density gate observe roles, names, landmarks and geometry, not a Svelte store or a CSS class."
    description = """The current Svelte shell keeps its own characterization tests. Those tests may use the store and class names. The contract gate may not.
Pixel-by-pixel or DOM-structure differential testing is out of scope. The Windows window smoke stays a platform check."""
    rationale = "The player will be rebuilt, possibly with another UI framework, and the screens the user relies on must survive that rebuild."
    governs = [
        ref.requirement("FP-UI-001"), ref.requirement("FP-UI-002"), ref.requirement("FP-UI-006")
        ref.component("webview_ui")
    ]
    rejected_alternatives = {
        svelte_store_as_oracle = "A rebuilt UI would have no such store, and the gate would have to be rewritten with the shell."
        screenshot_diff = "Fonts and platforms change pixels without changing whether a control is reachable or a list is dense enough."
    }
}
