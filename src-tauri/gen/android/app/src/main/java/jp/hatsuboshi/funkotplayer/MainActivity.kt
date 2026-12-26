package jp.hatsuboshi.funkotplayer

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.webkit.ScriptHandler
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

class MainActivity : TauriActivity() {
  private var playerView: WebView? = null
  private var statusTopScript: ScriptHandler? = null
  private var lastStatusTop: Int? = null
  private var webViewPaused = false

  // env(safe-area-inset-top) is the whole status bar, but some bars (the HiBy
  // R4's is 96px of 1280) are much taller than the icons drawn in them, which
  // leaves an empty band above the page. Android does not report where the
  // icons end; SystemUI centres them in a 24dp box, so the page may start
  // 12dp below the bar's middle, but never above a display cutout. The result
  // goes to CSS as --status-top (see tokens.css), on every document and on
  // the current one, and the WebView still gets the insets for env().
  override fun onWebViewCreate(webView: WebView) {
    playerView = webView
    // onStop's pauseTimers() stops every WebView in the process. When Android
    // recreates this activity (a font size change), only the old instance knows
    // it did, so the new page would stay blank.
    webView.resumeTimers()
    ViewCompat.setOnApplyWindowInsetsListener(webView) { view, insets ->
      val bar = insets.getInsets(WindowInsetsCompat.Type.statusBars()).top
      val cutout = insets.displayCutout?.safeInsetTop ?: 0
      val density = resources.displayMetrics.density
      val top = if (bar <= 0) 0 else maxOf(cutout, minOf(bar, bar / 2 + (12 * density).toInt()))
      if (top != lastStatusTop) {
        lastStatusTop = top
        val script = "document.documentElement.style.setProperty('--status-top','${top / density}px')"
        if (WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)) {
          statusTopScript?.remove()
          statusTopScript = WebViewCompat.addDocumentStartJavaScript(view as WebView, script, setOf("*"))
        }
        (view as WebView).evaluateJavascript(script, null)
      }
      ViewCompat.onApplyWindowInsets(view, insets)
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)

    // TauriActivity sets handleBackNavigation=false, so the platform default
    // finishes this activity. tao then sees the last window destroyed and
    // exits the process, which kills the playback FGS along with the UI.
    // Background the task instead: the process, cpal stream, and
    // PlaybackService stay up. A Recents swipe instead finishes the activity;
    // the Rust RunEvent.Exit handler ends the process without libc finalizers
    // and lets the next launch create a fresh runtime and WebView.
    onBackPressedDispatcher.addCallback(
      this,
      object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
          val view = playerView
          if (view == null) {
            moveTaskToBack(true)
            return
          }
          view.evaluateJavascript("window.dispatchEvent(new Event('funkot-back', { cancelable: true }))") { unhandled ->
            if (unhandled == "true" && !isFinishing && !isDestroyed) moveTaskToBack(true)
          }
        }
      },
    )

    // Needed to show the playback notification on Android 13+; without it
    // background playback (via PlaybackService) still works, the notification
    // just never appears.
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
      ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) !=
      PackageManager.PERMISSION_GRANTED
    ) {
      ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
    }

    // Cold-start share-sheet import (ACTION_SEND / ACTION_SEND_MULTIPLE, see
    // AndroidManifest.xml). The already-running path is onNewIntent below.
    //
    // Only on a genuinely fresh start (savedInstanceState == null): onCreate
    // also re-runs on a configuration change this Activity does not declare
    // in android:configChanges (e.g. fontScale/density -- a system font size
    // change) or on task/process restoration, and each of those replays the
    // same ACTION_SEND intent that launched it. Without this guard, that
    // would stage (and import) the same shared file a second time as
    // "song (2).mp3".
    if (savedInstanceState == null) {
      Import.onIntent(this, intent)
    }
  }

  override fun onStart() {
    super.onStart()
    if (webViewPaused) {
      playerView?.let {
        it.resumeTimers()
        it.onResume()
      }
      webViewPaused = false
    }
  }

  override fun onStop() {
    playerView?.let {
      it.onPause()
      it.pauseTimers()
      webViewPaused = true
    }
    super.onStop()
  }

  override fun onResume() {
    super.onResume()
    // Android takes the playback service away behind our back once it has been
    // paused for a while (see PlaybackService). Coming back to the screen is
    // both when we can notice and when starting one is allowed again.
    PlaybackService.reassertIfPlaying(this)
  }

  override fun onNewIntent(intent: Intent) {
    // Must run first: TauriActivity.onNewIntent (generated/TauriActivity.kt)
    // routes to PluginManager.onNewIntent / Rust.onNewIntent, and skipping it
    // would break Tauri.
    super.onNewIntent(intent)
    Import.onIntent(this, intent)
  }
}
