package jp.hatsuboshi.funkotplayer

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.content.res.Configuration
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.Uri
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import android.widget.Toast
import java.util.Locale
import org.json.JSONObject

/** MediaSession advertises toggle and dedicated play/pause transport callbacks with these bits. */
internal val MEDIA_SESSION_ACTIONS: Long =
    PlaybackState.ACTION_PLAY_PAUSE or
        PlaybackState.ACTION_PLAY or
        PlaybackState.ACTION_PAUSE or
        PlaybackState.ACTION_SKIP_TO_NEXT

/**
 * Foreground service whose only job is to keep this process foreground-
 * privileged while music plays in the background, plus own the MediaSession
 * that gives the player transport controls.
 *
 * It plays no audio itself: the cpal output stream lives on a dedicated Rust
 * thread started from the Tauri `start` command and keeps running for as long
 * as the process does. Without a `mediaPlayback`-typed foreground service,
 * Android mutes that stream (`mutedState:opControlAudio`) the moment the app
 * leaves the screen or the display turns off, even though the stream stays
 * alive.
 *
 * Foreground only while sound is actually coming out. Android reaps a
 * `mediaPlayback` service that sits in the foreground while paused: after
 * about ten minutes it demotes the service, destroys it a minute later, then
 * freezes and reclaims the process — silence, with no notification left to
 * come back through. So pausing drops the foreground state on our own terms
 * and detaches the notification, which survives the service (see
 * [publishState] and `playbackAlive` on the Rust side).
 *
 * The MediaSession therefore belongs to the process, not to this service.
 * Android destroys the service about a minute after it leaves the foreground
 * (`am_stop_idle_service`, measured), and a released session takes the shade's
 * media controls with it, dropping the listener's way back into the collapsed
 * silent-notification strip. Kept alive, the paused controls stay where a
 * music app's controls belong, and their callbacks start the service back up
 * — a media-session callback carries a short window in which starting a
 * foreground service is allowed again.
 *
 * The MediaSession is not decoration. A plain notification, even an ongoing one
 * with actions, lands in the silent section of the shade and gets collapsed into
 * the icon strip at the bottom, where it is effectively invisible. A MediaStyle
 * notification backed by a session is what puts the controls in the media area
 * of the shade and on the lock screen, which is where a music app belongs.
 */
class PlaybackService : Service() {
    companion object {
        private const val CHANNEL_ID = "playback"
        private const val NOTIFICATION_ID = 1
        private const val ACTION_TOGGLE = "jp.hatsuboshi.funkotplayer.action.TOGGLE"
        private const val ACTION_PLAY = "jp.hatsuboshi.funkotplayer.action.PLAY"
        private const val ACTION_PAUSE = "jp.hatsuboshi.funkotplayer.action.PAUSE"
        private const val ACTION_NEXT = "jp.hatsuboshi.funkotplayer.action.NEXT"
        private const val ACTION_FAVORITE = "jp.hatsuboshi.funkotplayer.action.FAVORITE"
        private const val EXTRA_FAVORITE_TARGET = "favorite_target"
        private const val ACTION_FLAG = "jp.hatsuboshi.funkotplayer.action.FLAG"
        private const val ACTION_SYNC = "jp.hatsuboshi.funkotplayer.action.SYNC"

        /** Must match the `action` values handled in `onNativeControl` (Rust). */
        private const val CONTROL_TOGGLE = 0
        private const val CONTROL_NEXT = 1
        private const val CONTROL_QUERY = 2
        private const val CONTROL_FLAG = 3
        private const val CONTROL_PLAY = 4
        private const val CONTROL_PAUSE = 5

        /** Must match Rust `Phase::Disconnected as u8`. */
        private const val PHASE_DISCONNECTED = 6

        private const val ACTION_FEEDBACK_MS = 4_000L

        init {
            // Same native library the rest of the app loads (see generated
            // Rust.kt); loading it again here is a no-op if it is already
            // resident. Kept as a cheap guarantee that `onNativeControl`
            // resolves even if this class is touched before MainActivity has
            // loaded the library.
            System.loadLibrary("funkot_player_lib")
        }

        /**
         * Set by [stopFrom] so [onDestroy] can tell the app taking the service
         * down from Android taking it down under us; only the latter leaves a
         * notification behind.
         */
        @Volatile
        private var deliberateStop = false

        /**
         * The live service, or null while none exists — the session outlives
         * it, so its callbacks have to work either way.
         */
        @Volatile
        private var instance: PlaybackService? = null

        /** Owned here, not by the service instance; see the class comment. */
        private var session: MediaSession? = null

        /** Application context the session's callbacks start the service from. */
        private var appContext: Context? = null

        @JvmStatic
        fun startFrom(context: Context) = startService(context, null)

        @JvmStatic
        fun stopFrom(context: Context) {
            deliberateStop = true
            context.stopService(Intent(context, PlaybackService::class.java))
        }

        /**
         * The listener pressed play or pause in the app. Like the notification
         * and the lock screen, that cancels the automatic resume after a call.
         * [syncFrom] alone must not: tracks changing also call it. Clears the
         * flag here, not in the posted sync, so a second press or the end of
         * the call cannot get ahead of it.
         */
        @JvmStatic
        fun listenerPressedFrom(context: Context) {
            instance?.pausedForTransientFocus = false
            syncFrom(context)
        }

        /** Re-read the paused flag and the track after either changed. */
        @JvmStatic
        fun syncFrom(context: Context) {
            val live = instance
            if (live != null) {
                live.mainHandler.post { live.syncInPlace() }
                return
            }
            startService(context, ACTION_SYNC)
        }

        /**
         * Put the foreground service back after Android took it away.
         *
         * Nothing tells the app that its service was demoted and reaped, and
         * the app is not allowed to start one from the background anyway. The
         * listener returning to the app is both when we can notice and when
         * the start is permitted again, so [MainActivity] calls this from
         * onResume. Idempotent: a service that is already up just re-publishes
         * its notification. Paused is left alone on purpose — being out of the
         * foreground is the point while nothing is playing.
         */
        @JvmStatic
        fun reassertIfPlaying(context: Context) {
            if (!playbackAlive()) return
            if ((onNativeControl(CONTROL_QUERY) and 1) != 0) return
            if (instance?.isForeground == true) return
            startFrom(context)
        }

        /**
         * Create the process-wide MediaSession, or return the live one.
         *
         * Callbacks route through the service when it exists and through the
         * same intents its notification buttons use when it does not, so one
         * path publishes state and brings the foreground service back.
         */
        private fun ensureSession(context: Context): MediaSession {
            session?.let { return it }
            val app = context.applicationContext
            appContext = app
            val created = MediaSession(app, "funkot-player").apply {
                setCallback(object : MediaSession.Callback() {
                    override fun onPlay() = setPausedFromSession(false)
                    override fun onPause() = setPausedFromSession(true)
                    override fun onSkipToNext() {
                        val svc = instance
                        if (svc == null) {
                            startService(app, ACTION_NEXT)
                        } else {
                            onNativeControl(CONTROL_NEXT)
                        }
                    }
                    override fun onCustomAction(action: String, extras: Bundle?) {
                        if (action != ACTION_FLAG && action != ACTION_FAVORITE) return
                        val svc = instance
                        if (svc == null) {
                            startService(app, action, extras)
                        } else if (action == ACTION_FAVORITE) {
                            svc.saveFavorite(extras?.getString(EXTRA_FAVORITE_TARGET))
                        } else {
                            onNativeControl(CONTROL_FLAG)
                            svc.showFlagFeedback(lastFlagOk())
                        }
                    }
                })
                isActive = true
            }
            session = created
            return created
        }

        /** Apply a dedicated MediaSession play or pause request idempotently. */
        private fun setPausedFromSession(paused: Boolean) {
            val svc = instance
            val action = if (paused) ACTION_PAUSE else ACTION_PLAY
            val control = if (paused) CONTROL_PAUSE else CONTROL_PLAY
            if (svc == null) {
                startService(appContext ?: return, action)
            } else {
                svc.pausedForTransientFocus = false
                svc.applyControlState(onNativeControl(control))
            }
        }

        private fun releaseSession() {
            session?.let {
                it.isActive = false
                it.release()
            }
            session = null
        }

        private fun startService(context: Context, action: String?, extras: Bundle? = null) {
            val intent = Intent(context, PlaybackService::class.java)
            if (action != null) intent.action = action
            if (extras != null) intent.putExtras(extras)
            try {
                androidx.core.content.ContextCompat.startForegroundService(context, intent)
            } catch (e: Exception) {
                // Android 12+ refuses a foreground-service start made from the
                // background (ForegroundServiceStartNotAllowedException), and
                // this is reached from the events thread as tracks change.
                // Audio does not depend on it; the notification just goes
                // stale until the next start that is allowed. Never let it
                // reach the JNI caller as a pending Java exception.
                Log.w("funkot", "startForegroundService($action): $e")
            }
        }

        /**
         * Packed control state after applying the action:
         * bit0 = paused; bits 1.. = phase discriminant (must match Rust).
         */
        @JvmStatic
        external fun onNativeControl(action: Int): Int

        /**
         * Whether a playback session still stands behind the notification.
         * False in a process the notification outlived (see the Rust
         * `playback_session_alive`).
         */
        @JvmStatic
        external fun playbackAlive(): Boolean

        /** Whether the last notification ⚑ persisted successfully. */
        @JvmStatic
        external fun lastFlagOk(): Boolean

        @JvmStatic
        external fun currentTrack(): String

        @JvmStatic
        external fun addFavorite(target: String): Boolean

        /** Stored UI locale, or empty to follow the device locale. */
        @JvmStatic
        external fun currentLocaleTag(): String
    }

    private var actionFeedback: String? = null

    /** Whether [startForeground] currently holds, so we detach exactly once. */
    @Volatile
    private var isForeground = false

    private val mainHandler = Handler(Looper.getMainLooper())
    private var clearActionFeedback: Runnable? = null
    private var channelCreatedForTag: String? = null
    private var cachedLocaleTag: String? = null
    private var cachedLocaleContext: Context? = null
    private var audioManager: AudioManager? = null
    private var audioFocusRequest: AudioFocusRequest? = null

    /**
     * Our focus request stands, so [audioFocusListener] hears when a call starts
     * and ends. True also while a call holds the focus itself.
     */
    private var hasAudioFocus = false

    /**
     * A call paused the music and its end resumes it. Any play or pause by the
     * listener clears this. Volatile: the app's button arrives off the main thread.
     */
    @Volatile
    private var pausedForTransientFocus = false
    private var noisyReceiverRegistered = false

    private val audioFocusListener = AudioManager.OnAudioFocusChangeListener { change ->
        if (!playbackAlive()) return@OnAudioFocusChangeListener
        when (change) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                pausedForTransientFocus = false
                abandonAudioFocus()
                applyControlState(onNativeControl(CONTROL_PAUSE))
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                val currentlyPaused = (onNativeControl(CONTROL_QUERY) and 1) != 0
                if (!currentlyPaused) {
                    pausedForTransientFocus = true
                    applyControlState(onNativeControl(CONTROL_PAUSE))
                }
            }
            AudioManager.AUDIOFOCUS_GAIN -> {
                if (pausedForTransientFocus) {
                    pausedForTransientFocus = false
                    applyControlState(onNativeControl(CONTROL_PLAY))
                }
            }
        }
    }

    private val becomingNoisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action != AudioManager.ACTION_AUDIO_BECOMING_NOISY) return
            if (!playbackAlive()) return
            pausedForTransientFocus = false
            applyControlState(onNativeControl(CONTROL_PAUSE))
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun localizedContext(tag: String = currentLocaleTag()): Context {
        if (tag.isBlank()) {
            cachedLocaleTag = tag
            cachedLocaleContext = this
            return this
        }
        val cached = cachedLocaleContext
        if (cached != null && cachedLocaleTag == tag) return cached
        val config = Configuration(resources.configuration)
        config.setLocale(Locale.forLanguageTag(tag))
        val created = createConfigurationContext(config)
        cachedLocaleTag = tag
        cachedLocaleContext = created
        return created
    }

    private fun text(resourceId: Int, ctx: Context = localizedContext(cachedLocaleTag ?: currentLocaleTag())): String =
        ctx.getString(resourceId)

    private fun ensureAudioFocus() {
        if (hasAudioFocus) return
        val manager = audioManager ?: getSystemService(AudioManager::class.java).also { audioManager = it } ?: return
        val request = audioFocusRequest ?: AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build(),
            )
            // The listener may play during a call. Without this Android drops the
            // request then, and the next call would not pause the music.
            .setAcceptsDelayedFocusGain(true)
            .setOnAudioFocusChangeListener(audioFocusListener, mainHandler)
            .build()
            .also { audioFocusRequest = it }
        hasAudioFocus = manager.requestAudioFocus(request) != AudioManager.AUDIOFOCUS_REQUEST_FAILED
    }

    private fun abandonAudioFocus() {
        if (!hasAudioFocus) return
        val manager = audioManager ?: getSystemService(AudioManager::class.java)
        val request = audioFocusRequest
        if (manager != null && request != null) {
            manager.abandonAudioFocusRequest(request)
        }
        hasAudioFocus = false
    }

    private fun setNoisyReceiver(active: Boolean) {
        if (active && !noisyReceiverRegistered) {
            val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                registerReceiver(becomingNoisyReceiver, filter, RECEIVER_NOT_EXPORTED)
            } else {
                registerReceiver(becomingNoisyReceiver, filter)
            }
            noisyReceiverRegistered = true
        } else if (!active && noisyReceiverRegistered) {
            try {
                unregisterReceiver(becomingNoisyReceiver)
            } catch (_: IllegalArgumentException) {
            }
            noisyReceiverRegistered = false
        }
    }

    private fun syncInPlace() {
        if (instance !== this) {
            startService(applicationContext, ACTION_SYNC)
            return
        }
        if (!playbackAlive()) {
            retireStaleNotification()
            return
        }
        publishState(onNativeControl(CONTROL_QUERY), fromStart = false)
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        audioManager = getSystemService(AudioManager::class.java)
        ensureSession(this)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // The paused notification outlives this service and can outlive the
        // process; Android keeps it posted for the package either way. A
        // transport tap landing in a process with nothing playing has nothing
        // to control, so retire the leftover rather than show dead controls.
        if (!playbackAlive()) {
            retireStaleNotification()
            return START_NOT_STICKY
        }

        val packed = when (intent?.action) {
            ACTION_TOGGLE -> {
                pausedForTransientFocus = false
                onNativeControl(CONTROL_TOGGLE)
            }
            ACTION_PLAY -> {
                pausedForTransientFocus = false
                onNativeControl(CONTROL_PLAY)
            }
            ACTION_PAUSE -> {
                pausedForTransientFocus = false
                onNativeControl(CONTROL_PAUSE)
            }
            ACTION_NEXT -> onNativeControl(CONTROL_NEXT)
            ACTION_FAVORITE -> onNativeControl(CONTROL_QUERY).also {
                saveFavorite(intent.getStringExtra(EXTRA_FAVORITE_TARGET), publishNow = false)
            }
            ACTION_FLAG -> onNativeControl(CONTROL_FLAG).also {
                showFlagFeedback(lastFlagOk(), publishNow = false)
            }
            // Also covers the first start (null action): query, never assume.
            else -> onNativeControl(CONTROL_QUERY)
        }
        publishState(packed, fromStart = true)

        // Not sticky: playback state lives in the Rust process, so a service
        // the OS recreates on its own after a kill would post transport
        // controls with nothing behind them. Better to let the session end with
        // the process.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        clearActionFeedback?.let { mainHandler.removeCallbacks(it) }
        clearActionFeedback = null
        setNoisyReceiver(false)
        abandonAudioFocus()
        instance = null
        // Android destroys this service about a minute after it leaves the
        // foreground, which for us means "the listener paused a while ago".
        // Leave the session and its notification standing: together they are
        // the way back, and the session's callbacks start this service again.
        // A stop we asked for, or playback that is gone, means nobody is
        // coming back — take both down instead.
        if (deliberateStop || !playbackAlive()) {
            leaveForeground(remove = true)
            releaseSession()
        }
        deliberateStop = false
        super.onDestroy()
    }

    /** Re-publish state and notification after a control came from the session. */
    private fun applyControlState(packed: Int) = publishState(packed)

    /**
     * Publish one control state everywhere it shows: the MediaSession, the
     * notification, and whether we are a foreground service at all.
     *
     * @param fromStart this came from [onStartCommand], so the system is
     *   waiting on a startForeground call for it.
     */
    private fun publishState(packed: Int, fromStart: Boolean = false) {
        val paused = (packed and 1) != 0
        val phase = packed ushr 1
        val localeTag = currentLocaleTag()
        val localeCtx = localizedContext(localeTag)
        val track = JSONObject(currentTrack())
        val title = track.getString("title")

        ensureChannel(localeTag, localeCtx)
        setPlaybackState(paused, phase, track, localeCtx)
        setSessionMetadata(title, track.getString("artist"))
        val notification = buildNotification(paused, phase, track, localeCtx)

        if (!paused) {
            ensureAudioFocus()
            setNoisyReceiver(true)
            enterForeground(notification)
            return
        }

        setNoisyReceiver(false)
        if (!pausedForTransientFocus) {
            abandonAudioFocus()
        }
        if (fromStart) {
            enterForeground(notification)
        } else {
            getSystemService(NotificationManager::class.java)
                .notify(NOTIFICATION_ID, notification)
        }
        leaveForeground(remove = false)
    }

    private fun enterForeground(notification: Notification) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
                )
            } else {
                // The service-type overload of startForeground is API 29+; below
                // that, foregroundServiceType in the manifest is just metadata.
                startForeground(NOTIFICATION_ID, notification)
            }
            isForeground = true
        } catch (e: Exception) {
            // Android 12+ can refuse a foreground start made from the
            // background. Post the notification anyway — it is the listener's
            // way back — and let the next allowed start re-assert the service.
            Log.w("funkot", "startForeground: $e")
            getSystemService(NotificationManager::class.java)
                .notify(NOTIFICATION_ID, notification)
        }
    }

    /** Leave the foreground, keeping (`remove = false`) the notification. */
    private fun leaveForeground(remove: Boolean) {
        if (isForeground) {
            stopForeground(if (remove) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH)
            isForeground = false
        } else if (remove) {
            getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID)
        }
    }

    /**
     * Take down a notification whose playback session is gone and stop.
     *
     * Still goes foreground first: this start came from a `PendingIntent` the
     * stale notification owns, so the five-second startForeground contract
     * applies here too.
     */
    private fun retireStaleNotification() {
        val localeTag = currentLocaleTag()
        val localeCtx = localizedContext(localeTag)
        ensureChannel(localeTag, localeCtx)
        enterForeground(buildNotification(true, 0, JSONObject(currentTrack()), localeCtx))
        leaveForeground(remove = true)
        releaseSession()
        stopSelf()
    }

    private fun showFlagFeedback(ok: Boolean, publishNow: Boolean = true) {
        showFeedback(if (ok) R.string.notification_flag_saved else R.string.notification_flag_failed, publishNow)
    }

    private fun saveFavorite(target: String?, publishNow: Boolean = true) {
        val ok = target != null && addFavorite(target)
        showFeedback(if (ok) R.string.notification_favorite_saved else R.string.notification_favorite_failed, publishNow)
    }

    private fun showFeedback(resourceId: Int, publishNow: Boolean = true) {
        val msg = text(resourceId)
        actionFeedback = msg
        Log.i("funkot", "notification feedback: $msg")
        Toast.makeText(this, msg, Toast.LENGTH_SHORT).show()

        clearActionFeedback?.let { mainHandler.removeCallbacks(it) }
        if (publishNow) {
            val packed = onNativeControl(CONTROL_QUERY)
            applyControlState(packed)
        }

        val clear = Runnable {
            actionFeedback = null
            clearActionFeedback = null
            applyControlState(onNativeControl(CONTROL_QUERY))
        }
        clearActionFeedback = clear
        mainHandler.postDelayed(clear, ACTION_FEEDBACK_MS)
    }

    private fun setSessionMetadata(title: String, artist: String) {
        // Android 13+ media UI ignores Notification.setSubText; while feedback
        // is active, surface it on the artist line the controls already show.
        val displayArtist = actionFeedback ?: artist
        val session = session ?: return
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_ARTIST, displayArtist)
                .build(),
        )
    }

    private fun setPlaybackState(paused: Boolean, phase: Int, track: JSONObject, localeCtx: Context) {
        val state = when {
            phase == PHASE_DISCONNECTED -> PlaybackState.STATE_BUFFERING
            paused -> PlaybackState.STATE_PAUSED
            else -> PlaybackState.STATE_PLAYING
        }
        val session = session ?: return
        val builder = PlaybackState.Builder().setActions(MEDIA_SESSION_ACTIONS)
        track.optJSONObject("target")?.let { target ->
            builder.addCustomAction(
                PlaybackState.CustomAction.Builder(
                    ACTION_FAVORITE,
                    text(if (track.getBoolean("favorite")) R.string.notification_favorite_saved else R.string.notification_favorite_add, localeCtx),
                    if (track.getBoolean("favorite")) R.drawable.ic_favorite else R.drawable.ic_favorite_border,
                ).setExtras(Bundle().apply {
                    putString(EXTRA_FAVORITE_TARGET, target.toString())
                }).build(),
            )
        }
        session.setPlaybackState(
            builder.addCustomAction(
                PlaybackState.CustomAction.Builder(
                    ACTION_FLAG,
                    "⚑",
                    R.drawable.ic_flag,
                ).build(),
            )
                .setState(
                    state,
                    PlaybackState.PLAYBACK_POSITION_UNKNOWN,
                    1.0f,
                )
                .build(),
        )
    }

    private fun ensureChannel(localeTag: String, localeCtx: Context) {
        if (channelCreatedForTag == localeTag) return
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                text(R.string.notification_channel_playback, localeCtx),
                NotificationManager.IMPORTANCE_LOW,
            ),
        )
        channelCreatedForTag = localeTag
    }

    /**
     * getForegroundService, not getService: while paused we are not a
     * foreground service (and may not be running at all), so a plain
     * background start of ⏵ would be refused. Starting as a foreground
     * service is what the tap is allowed to do — [onStartCommand] holds up
     * its end by calling startForeground on every path.
     */
    private fun selfIntent(action: String, requestCode: Int, target: JSONObject? = null): PendingIntent =
        PendingIntent.getForegroundService(
            this,
            requestCode,
            Intent(this, PlaybackService::class.java).setAction(action).apply {
                if (target != null) {
                    data = Uri.Builder().scheme("funkot-favorite").authority("track")
                        .appendPath(target.getString("expected_hash"))
                        .appendPath(target.getString("path")).build()
                    putExtra(EXTRA_FAVORITE_TARGET, target.toString())
                }
            },
            PendingIntent.FLAG_IMMUTABLE,
        )

    private fun buildNotification(paused: Boolean, phase: Int, track: JSONObject, localeCtx: Context): Notification {
        val contentIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java)
                .setFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )

        val toggle = Notification.Action.Builder(
            Icon.createWithResource(this, if (paused) R.drawable.ic_play else R.drawable.ic_pause),
            text(if (paused) R.string.notification_play else R.string.notification_pause, localeCtx),
            selfIntent(ACTION_TOGGLE, 0),
        ).build()
        val next = Notification.Action.Builder(
            Icon.createWithResource(this, R.drawable.ic_next),
            text(R.string.notification_next, localeCtx),
            selfIntent(ACTION_NEXT, 1),
        ).build()
        val flag = Notification.Action.Builder(
            Icon.createWithResource(this, R.drawable.ic_flag),
            "⚑",
            selfIntent(ACTION_FLAG, 2),
        ).build()

        val contentText = when {
            phase == PHASE_DISCONNECTED -> text(R.string.notification_output_disconnected, localeCtx)
            paused -> text(R.string.notification_paused, localeCtx)
            else -> text(R.string.notification_playing, localeCtx)
        }

        val target = track.optJSONObject("target")
        val favorite = target?.let {
            Notification.Action.Builder(
                Icon.createWithResource(this, if (track.getBoolean("favorite")) R.drawable.ic_favorite else R.drawable.ic_favorite_border),
                text(if (track.getBoolean("favorite")) R.string.notification_favorite_saved else R.string.notification_favorite_add, localeCtx),
                selfIntent(ACTION_FAVORITE, 3, it),
            ).build()
        }
        val style = Notification.MediaStyle().setShowActionsInCompactView(0, 1, 2)
        session?.let { style.setMediaSession(it.sessionToken) }

        val builder = Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_play)
            .setContentTitle(track.getString("title"))
            .setContentText(contentText)
            // Ongoing only while playing: paused, this is no longer a
            // foreground-service notification and may outlive the process, so
            // it must not also claim to be undismissable. (MediaStyle still
            // adds NO_CLEAR of its own while the session lives — measured on
            // Android 17.)
            .setOngoing(!paused)
            .setContentIntent(contentIntent)
            .addAction(toggle)
            .addAction(next)
        favorite?.let { builder.addAction(it) }
        builder.addAction(flag).setStyle(style)
        actionFeedback?.let { builder.setSubText(it) }
        return builder.build()
    }
}
