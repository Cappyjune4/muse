// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.
package app.rufin.rufin.podcasts

import android.content.Context
import android.content.Intent
import android.text.format.DateFormat
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.rufin.rufin.app.RufinConnection
import app.rufin.rufin.core.AndroidPodcasts
import app.rufin.rufin.core.translate
import app.rufin.rufin.player.PlayerConnection
import app.rufin.rufin.shared.rufin_core.EpisodeView
import app.rufin.rufin.shared.rufin_core.FoundShow
import app.rufin.rufin.shared.rufin_core.Route
import app.rufin.rufin.shared.rufin_core.ShowView
import app.rufin.rufin.ui.Artwork
import app.rufin.rufin.ui.CoverShape
import app.rufin.rufin.ui.LocalPlayerBottomPadding
import app.rufin.rufin.ui.RufinIcon
import app.rufin.rufin.ui.rememberArtwork
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val CONTINUE_LIMIT = 6
private const val LATEST_LIMIT = 12u
private const val EPISODE_PAGE = 60

/** What the Podcasts pages read, kept fresh: every change in core's podcasts reads them again. */
@androidx.annotation.OptIn(androidx.media3.common.util.UnstableApi::class)
@Composable
private fun rememberPodcasts(model: RufinConnection): Pair<AndroidPodcasts?, Long> {
    var bridge by remember { mutableStateOf<AndroidPodcasts?>(null) }
    var version by remember { mutableLongStateOf(0L) }
    val service = model.service
    LaunchedEffect(service, model.ready) {
        if (!model.ready) return@LaunchedEffect
        val podcasts = service?.runtime?.value?.getOrNull()?.podcasts() ?: return@LaunchedEffect
        bridge = podcasts
        var seen = podcasts.changeCount()
        version++
        while (true) {
            seen = podcasts.changedAfter(seen)
            version++
        }
    }
    return bridge to version
}

/** The Podcasts page: Continue listening, the latest episodes and your shows, and finding new ones. */
@Composable
internal fun PodcastsContent(model: RufinConnection, player: PlayerConnection) {
    val (podcasts, version) = rememberPodcasts(model)
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var query by remember { mutableStateOf("") }
    var found by remember { mutableStateOf<List<FoundShow>?>(null) }
    var searching by remember { mutableStateOf(false) }
    val bridge = podcasts ?: return
    val shows = remember(version) { bridge.shows() }
    val continuing = remember(version) { bridge.inProgress().take(CONTINUE_LIMIT) }
    val latest = remember(version) { bridge.latest(LATEST_LIMIT) }
    val handoff = remember(version) { bridge.handoff() }
    val syncStatus = remember(version) { bridge.syncStatus() }

    // Opening the page looks for new episodes, as muSE's other apps do.
    LaunchedEffect(bridge) { runCatching { bridge.refreshAll() } }
    // muSE Sync reads every 2 minutes only while the page is on screen, to spare the battery.
    DisposableEffect(bridge) {
        bridge.setSyncDeviceName(android.os.Build.MODEL.orEmpty())
        bridge.watchSync(true)
        onDispose { bridge.watchSync(false) }
    }

    val import = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) model.runAction {
            val xml = withContext(Dispatchers.IO) {
                context.contentResolver.openInputStream(uri)?.use { it.bufferedReader().readText() }
            } ?: return@runAction
            val imported = bridge.importOpml(xml)
            model.showFeedback("${imported.added} ${translate("shows added")}" +
                if (imported.failed > 0u) ", ${imported.failed} ${translate("could not be read")}" else "")
        }
    }
    val export = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("text/x-opml")) { uri ->
        if (uri != null) model.runAction {
            val opml = bridge.exportOpml()
            withContext(Dispatchers.IO) { context.contentResolver.openOutputStream(uri)?.use { it.write(opml.toByteArray()) } }
            model.showFeedback(translate("Podcasts exported"))
        }
    }

    fun enter() {
        val text = query.trim()
        if (text.isEmpty()) { found = null; return }
        if (text.startsWith("http://") || text.startsWith("https://")) {
            model.runAction {
                val show = bridge.preview(text)
                model.browse.openRoute(Route.PodcastShow(show.feedUrl), show.title)
            }
            return
        }
        searching = true
        scope.launch {
            try { found = bridge.search(text) }
            catch (error: Exception) { model.runAction { throw error } }
            finally { searching = false }
        }
    }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp,
        bottom = 16.dp + LocalPlayerBottomPadding.current + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())) {
        item {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                OutlinedTextField(query, { query = it; if (it.isEmpty()) found = null }, Modifier.weight(1f),
                    placeholder = { Text(translate("Find a show or paste a feed address")) }, singleLine = true,
                    leadingIcon = { RufinIcon("rufin-search-symbolic", null, Modifier.size(20.dp)) },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                    keyboardActions = KeyboardActions(onSearch = { enter() }))
                IconButton({ model.runAction { bridge.refreshAll() } }) {
                    RufinIcon("rufin-view-refresh-symbolic", translate("Check for new episodes"))
                }
                IconButton({ import.launch(arrayOf("*/*")) }) {
                    RufinIcon("rufin-document-open-symbolic", translate("Import podcasts (OPML)"))
                }
                IconButton({ export.launch("muse-podcasts.opml") }) {
                    RufinIcon("rufin-document-save-symbolic", translate("Export podcasts (OPML)"))
                }
            }
        }
        if (searching) item { LinearProgressIndicator(Modifier.fillMaxWidth().padding(vertical = 8.dp)) }
        handoff?.let { offer -> item { HandoffCard(model, bridge, player, offer) } }
        found?.let { results ->
            item { SectionHeading(if (results.isEmpty()) translate("No shows found") else translate("Found")) }
            item {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(results, key = { it.feedUrl }) { show ->
                        ShowTile(show.title, if (show.followed) translate("Following") else show.author, show.artworkBinding, player) {
                            model.runAction {
                                val read = if (show.followed) bridge.show(show.feedUrl) ?: return@runAction else bridge.preview(show.feedUrl)
                                model.browse.openRoute(Route.PodcastShow(read.feedUrl), read.title)
                            }
                        }
                    }
                }
            }
        }
        if (shows.isEmpty() && found == null) item {
            Column(Modifier.fillMaxWidth().padding(vertical = 48.dp), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                RufinIcon("rufin-podcast-symbolic", null, Modifier.size(64.dp), MaterialTheme.colorScheme.onSurfaceVariant)
                Text(translate("No podcasts yet"), style = MaterialTheme.typography.titleMedium)
                Text(translate("Search for a show above, paste a feed address, or import an OPML file from another podcast app."),
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (continuing.isNotEmpty()) {
            item { SectionHeading(translate("Continue listening")) }
            items(continuing, key = { "c" + it.key }) { EpisodeRow(model, bridge, player, it, withShow = true) }
        }
        if (latest.isNotEmpty()) {
            item { SectionHeading(translate("Latest episodes")) }
            items(latest, key = { "l" + it.key }) { EpisodeRow(model, bridge, player, it, withShow = true) }
        }
        if (shows.isNotEmpty()) {
            item { SectionHeading(translate("Your shows")) }
            item {
                LazyRow(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(shows, key = { it.feedUrl }) { show ->
                        ShowTile(show.title, if (show.unplayed > 0u) "${show.unplayed} ${translate("new")}" else show.author,
                            show.artworkBinding, player) { model.browse.openRoute(Route.PodcastShow(show.feedUrl), show.title) }
                    }
                }
            }
        }
        item { SyncRow(model, bridge, syncStatus) }
    }
}

/** A show's page: its picture, title and description, Follow and Share, then its episodes. */
@Composable
internal fun PodcastShowContent(model: RufinConnection, player: PlayerConnection, feedUrl: String) {
    val (podcasts, version) = rememberPodcasts(model)
    val context = LocalContext.current
    var shown by remember(feedUrl) { mutableIntStateOf(EPISODE_PAGE) }
    val bridge = podcasts ?: return
    val show = remember(version, feedUrl) { bridge.show(feedUrl) }
    val episodes = remember(version, feedUrl) { bridge.episodes(feedUrl) }
    // A show not followed and not read yet (from a link): read it, and the page follows.
    LaunchedEffect(bridge, feedUrl) { if (bridge.show(feedUrl) == null) model.runAction { bridge.preview(feedUrl) } }
    if (show == null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator() }
        return
    }
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 72.dp,
        bottom = 16.dp + LocalPlayerBottomPadding.current + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())) {
        item { ShowHeader(model, bridge, player, show, context) }
        item { SectionHeading("${episodes.size} ${translate("episodes")}") }
        items(episodes.take(shown), key = { it.key }) { EpisodeRow(model, bridge, player, it, withShow = false) }
        if (shown < episodes.size) item {
            Box(Modifier.fillMaxWidth().padding(8.dp), contentAlignment = Alignment.Center) {
                OutlinedButton({ shown += EPISODE_PAGE }) { Text(translate("Show more")) }
            }
        }
    }
}

@Composable
private fun ShowHeader(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection, show: ShowView, context: Context) {
    Column(Modifier.fillMaxWidth().padding(bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp)) {
            PodcastCover(show.artworkBinding, player, 128.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(show.title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold)
                if (show.author.isNotEmpty()) Text(show.author, style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        if (show.description.isNotEmpty()) {
            var expanded by remember(show.feedUrl) { mutableStateOf(false) }
            Text(show.description, Modifier.clickable { expanded = !expanded }, style = MaterialTheme.typography.bodyMedium,
                maxLines = if (expanded) Int.MAX_VALUE else 4, overflow = TextOverflow.Ellipsis)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (show.followed) OutlinedButton({ model.runAction { bridge.unfollow(show.feedUrl) } }) { Text(translate("Unfollow")) }
            else Button({ model.runAction { bridge.follow(show.feedUrl) } }) { Text(translate("Follow")) }
            IconButton({ share(context, show.title, bridge.showLink(show.feedUrl)) }) {
                RufinIcon("rufin-share-symbolic", translate("Share"))
            }
        }
    }
}

@Composable
private fun EpisodeRow(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection, episode: EpisodeView, withShow: Boolean) {
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth().padding(vertical = 4.dp).clip(CardDefaults.shape)
        .clickable { model.runAction { bridge.play(episode.key) } }) {
        Row(Modifier.padding(8.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PodcastCover(episode.artworkBinding, player, 56.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(episode.title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall,
                    color = if (episode.playing) MaterialTheme.colorScheme.primary else LocalContentColor.current)
                Text(facts(context, episode, withShow), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (episode.positionMillis > 0 && !episode.played && episode.durationMillis > 0)
                    LinearProgressIndicator({ (episode.positionMillis.toFloat() / episode.durationMillis).coerceIn(0f, 1f) },
                        Modifier.fillMaxWidth().padding(top = 4.dp))
            }
            IconButton({ model.runAction { bridge.setPlayed(episode.key, !episode.played) } }) {
                RufinIcon("rufin-object-select-symbolic", translate(if (episode.played) "Mark as unplayed" else "Mark as played"),
                    tint = if (episode.played) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant)
            }
            IconButton({ bridge.episodeLink(episode.key)?.let { share(context, episode.title, it) } }) {
                RufinIcon("rufin-share-symbolic", translate("Share"), Modifier.size(20.dp))
            }
        }
    }
}

@Composable
private fun ShowTile(title: String, detail: String, binding: ByteArray?, player: PlayerConnection, onClick: () -> Unit) {
    Column(Modifier.width(132.dp).clip(CoverShape).clickable(onClick = onClick).padding(bottom = 4.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp)) {
        PodcastCover(binding, player, 132.dp)
        Text(title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
        if (detail.isNotEmpty()) Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A show's or an episode's picture; one without shows the microphone on the fallback tile. */
@Composable
private fun PodcastCover(binding: ByteArray?, player: PlayerConnection, size: Dp) {
    val cover = rememberArtwork(binding, player, with(LocalDensity.current) { size.roundToPx() })
    if (cover.image == null && cover.missing) Box(Modifier.size(size).clip(CoverShape)
        .background(MaterialTheme.colorScheme.onSurface.copy(alpha = .11f)), contentAlignment = Alignment.Center) {
        RufinIcon("rufin-podcast-symbolic", null, Modifier.size(size / 2), MaterialTheme.colorScheme.onSurfaceVariant)
    } else Artwork(cover, Modifier.size(size))
}

@Composable
private fun SectionHeading(text: String) {
    Text(text, Modifier.padding(top = 16.dp, bottom = 8.dp), style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.Bold)
}

/** "3 Nov 2026 · 1 h 5 min", or "… · 12 min left" part way through. */
private fun facts(context: Context, episode: EpisodeView, withShow: Boolean): String {
    val parts = mutableListOf<String>()
    if (withShow) parts += episode.showTitle
    if (episode.published > 0) parts += DateFormat.getMediumDateFormat(context).format(java.util.Date(episode.published))
    val left = episode.durationMillis - episode.positionMillis
    when {
        episode.played -> parts += translate("Played")
        episode.positionMillis > 0 && left > 0 -> parts += "${minutes(left)} ${translate("left")}"
        episode.durationMillis > 0 -> parts += minutes(episode.durationMillis)
    }
    return parts.joinToString(" · ")
}

private fun minutes(millis: Long): String {
    val minutes = (millis / 60_000).coerceAtLeast(1)
    return if (minutes >= 60) "${minutes / 60} h ${minutes % 60} min" else "$minutes min"
}

/** Hands a muSE link to Android's share sheet. */
private fun share(context: Context, name: String, link: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, "$name\n$link")
    context.startActivity(Intent.createChooser(send, translate("Share")))
}

/** "Continue here?": another device's newer listen, to play here or put away. */
@Composable
private fun HandoffCard(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection,
    offer: app.rufin.rufin.shared.rufin_core.Handoff) {
    Card(Modifier.fillMaxWidth().padding(vertical = 8.dp), colors = CardDefaults.cardColors(MaterialTheme.colorScheme.primaryContainer)) {
        Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PodcastCover(offer.artworkBinding, player, 56.dp)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(translate("Continue here?"), style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                Text(offer.title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall)
                Text("${offer.showTitle} · ${minutes(offer.positionMillis)} ${translate("in, on")} ${offer.device}", maxLines = 1,
                    overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Row(Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 8.dp), horizontalArrangement = Arrangement.End) {
            TextButton({ bridge.dismissHandoff() }) { Text(translate("Not now")) }
            Button({ model.runAction { bridge.takeHandoff() } }) { Text(translate("Play")) }
        }
    }
}

/** muSE Sync: on or off, when it last synced, and Sync now. */
@Composable
private fun SyncRow(model: RufinConnection, bridge: AndroidPodcasts, status: app.rufin.rufin.shared.rufin_core.SyncStatus) {
    Row(Modifier.fillMaxWidth().padding(top = 24.dp), verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Column(Modifier.weight(1f)) {
            Text(translate("muSE Sync"), style = MaterialTheme.typography.titleSmall)
            Text(when {
                !status.enabled -> translate("Off: your places and shows stay on this phone.")
                status.message.isEmpty() -> translate("Shares your places and shows with your other muSEs, signed in with Jellyfin.")
                else -> status.message
            }, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (status.enabled) IconButton({ model.runAction { bridge.syncNow() } }) {
            RufinIcon("rufin-view-refresh-symbolic", translate("Sync now"))
        }
        Switch(status.enabled, { bridge.setSyncEnabled(it) })
    }
}
