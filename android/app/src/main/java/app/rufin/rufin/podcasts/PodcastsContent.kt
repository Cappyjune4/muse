// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.
package app.rufin.rufin.podcasts

import android.content.Context
import android.content.Intent
import android.text.format.DateFormat
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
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

private const val CONTINUE_LIMIT = 10
private const val LATEST_LIMIT = 20u
private const val EPISODE_PAGE = 60
private val CARD_WIDTH = 200.dp
private val SHOW_SIZE = 148.dp
private val ROW_COVER = 56.dp

/** What the Podcasts page's buttons in the app bar ask of it, as RadioState does for Radio. */
internal class PodcastsState {
    var finding by mutableStateOf(false)
    var refreshes by mutableIntStateOf(0)
    var importing by mutableStateOf(false)
    var exporting by mutableStateOf(false)
}

/** The Podcasts page's buttons in the app bar: Find a show, Check for new episodes, and More. `button`
 *  draws one as the bar draws its others (icon, label, on click, selected). */
@Composable
internal fun PodcastsBarButtons(state: PodcastsState, button: @Composable (String, String, () -> Unit, Boolean) -> Unit) {
    button("rufin-search-symbolic", "Find a show", { state.finding = !state.finding }, state.finding)
    button("rufin-view-refresh-symbolic", "Check for new episodes", { state.refreshes++ }, false)
    var menu by remember { mutableStateOf(false) }
    Box {
        button("rufin-view-more-symbolic", "More", { menu = true }, false)
        DropdownMenu(menu, { menu = false }) {
            DropdownMenuItem(text = { Text(translate("Import podcasts (OPML)")) }, onClick = { menu = false; state.importing = true })
            DropdownMenuItem(text = { Text(translate("Export podcasts (OPML)")) }, onClick = { menu = false; state.exporting = true })
        }
    }
}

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

/** The Podcasts page, laid out as muSE's: Continue listening as cards, your shows as covers, then the
 *  latest episodes; finding a show opens over the top. */
@Composable
internal fun PodcastsContent(model: RufinConnection, player: PlayerConnection, state: PodcastsState) {
    val (podcasts, version) = rememberPodcasts(model)
    val context = LocalContext.current
    val bridge = podcasts ?: return
    val shows = remember(version) { bridge.shows() }
    val continuing = remember(version) { bridge.inProgress().take(CONTINUE_LIMIT) }
    val latest = remember(version) { bridge.latest(LATEST_LIMIT) }
    val handoff = remember(version) { bridge.handoff() }
    val syncStatus = remember(version) { bridge.syncStatus() }

    // Opening the page, and the bar's refresh, look for new episodes, as muSE's other apps do.
    LaunchedEffect(bridge, state.refreshes) { runCatching { bridge.refreshAll() } }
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
    LaunchedEffect(state.importing) { if (state.importing) { state.importing = false; import.launch(arrayOf("*/*")) } }
    LaunchedEffect(state.exporting) { if (state.exporting) { state.exporting = false; export.launch("muse-podcasts.opml") } }

    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 8.dp,
        bottom = 16.dp + LocalPlayerBottomPadding.current + WindowInsets.navigationBars.asPaddingValues().calculateBottomPadding())) {
        if (state.finding) item { FindShow(model, bridge, player) { state.finding = false } }
        handoff?.let { offer -> item { Box(Modifier.padding(horizontal = 16.dp)) { HandoffCard(model, bridge, player, offer) } } }
        if (shows.isEmpty() && !state.finding) item {
            Column(Modifier.fillMaxWidth().padding(horizontal = 32.dp, vertical = 48.dp), horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                RufinIcon("rufin-podcast-symbolic", null, Modifier.size(64.dp), MaterialTheme.colorScheme.onSurfaceVariant)
                Text(translate("No podcasts yet"), style = MaterialTheme.typography.titleMedium)
                Text(translate("Find a show with the search button above, or import an OPML file from another podcast app."),
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Button({ state.finding = true }) { Text(translate("Find a show")) }
            }
        }
        if (continuing.isNotEmpty()) {
            item { SectionHeading(translate("Continue listening")) }
            item {
                LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(continuing, key = { it.key }) { ContinueCard(model, bridge, player, it) }
                }
            }
        }
        if (shows.isNotEmpty()) {
            item { SectionHeading(translate("Your shows")) }
            item {
                LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    items(shows, key = { it.feedUrl }) { show ->
                        ShowTile(show.title, show.author, show.unplayed, show.artworkBinding, player) {
                            model.browse.openRoute(Route.PodcastShow(show.feedUrl), show.title)
                        }
                    }
                }
            }
        }
        if (latest.isNotEmpty()) {
            item { SectionHeading(translate("Latest episodes")) }
            items(latest, key = { "l" + it.key }) { EpisodeRow(model, bridge, player, it, withShow = true) }
        }
        item { Box(Modifier.padding(horizontal = 16.dp)) { DownloadsSection(bridge, version) } }
        item { Box(Modifier.padding(horizontal = 16.dp)) { SyncRow(model, bridge, syncStatus) } }
    }
}

/** Finding a show: one wide field, then what Apple Podcasts and fyyd found. A feed address opens its show. */
@Composable
private fun FindShow(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection, onClose: () -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    var found by remember { mutableStateOf<List<FoundShow>?>(null) }
    var searching by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    fun enter() {
        val text = query.trim()
        if (text.isEmpty()) return
        if (text.startsWith("http://") || text.startsWith("https://")) {
            model.runAction {
                val show = bridge.preview(text)
                onClose()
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
    Column(Modifier.fillMaxWidth().padding(bottom = 8.dp)) {
        OutlinedTextField(query, { query = it }, Modifier.fillMaxWidth().padding(horizontal = 16.dp).focusRequester(focus),
            placeholder = { Text(translate("Find a show"), maxLines = 1) },
            supportingText = { Text(translate("Or paste a feed address"), maxLines = 1) }, singleLine = true,
            shape = RoundedCornerShape(28.dp),
            leadingIcon = { RufinIcon("rufin-search-symbolic", null, Modifier.size(20.dp)) },
            trailingIcon = { IconButton(onClose) { RufinIcon("rufin-window-close-symbolic", translate("Close"), Modifier.size(20.dp)) } },
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { enter() }))
        if (searching) LinearProgressIndicator(Modifier.fillMaxWidth().padding(horizontal = 16.dp))
        found?.let { results ->
            if (results.isEmpty()) Text(translate("No shows found"), Modifier.padding(16.dp),
                color = MaterialTheme.colorScheme.onSurfaceVariant)
            else LazyRow(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                items(results, key = { it.feedUrl }) { show ->
                    ShowTile(show.title, if (show.followed) translate("Following") else show.author, 0u, show.artworkBinding, player) {
                        model.runAction {
                            val read = if (show.followed) bridge.show(show.feedUrl) ?: return@runAction else bridge.preview(show.feedUrl)
                            model.browse.openRoute(Route.PodcastShow(read.feedUrl), read.title)
                        }
                    }
                }
            }
        }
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
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 72.dp,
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
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp).padding(bottom = 8.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            PodcastCover(show.artworkBinding, player, 132.dp, square = true)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(show.title, style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.Bold, maxLines = 3,
                    overflow = TextOverflow.Ellipsis)
                if (show.author.isNotEmpty()) Text(show.author, style = MaterialTheme.typography.bodyMedium, maxLines = 2,
                    overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (show.followed) FilledTonalButton({ model.runAction { bridge.unfollow(show.feedUrl) } }) { Text(translate("Following")) }
            else Button({ model.runAction { bridge.follow(show.feedUrl) } }) { Text(translate("Follow")) }
            IconButton({ share(context, show.title, bridge.showLink(show.feedUrl)) }) {
                RufinIcon("rufin-share-symbolic", translate("Share"))
            }
        }
        if (show.description.isNotEmpty()) {
            var expanded by remember(show.feedUrl) { mutableStateOf(false) }
            Text(show.description, Modifier.clickable { expanded = !expanded }, style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = if (expanded) Int.MAX_VALUE else 3, overflow = TextOverflow.Ellipsis)
        }
    }
}

/** Continue listening: the episode's picture with Play on it and how far you got under it, then its title. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ContinueCard(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection, episode: EpisodeView) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Column(Modifier.width(CARD_WIDTH).clip(RoundedCornerShape(16.dp))
        .background(MaterialTheme.colorScheme.surfaceContainerHigh)
        .combinedClickable(onClick = { model.runAction { bridge.play(episode.key) } }, onLongClick = { menu = true })) {
        Box {
            PodcastCover(episode.artworkBinding, player, CARD_WIDTH, square = true)
            FilledIconButton({ model.runAction { bridge.play(episode.key) } }, Modifier.align(Alignment.BottomEnd).padding(10.dp).size(48.dp)) {
                RufinIcon("rufin-media-playback-start-symbolic", translate("Play"), Modifier.size(24.dp))
            }
        }
        if (episode.durationMillis > 0) LinearProgressIndicator({ (episode.positionMillis.toFloat() / episode.durationMillis).coerceIn(0f, 1f) },
            Modifier.fillMaxWidth().height(4.dp), drawStopIndicator = {})
        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(episode.title, maxLines = 2, minLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.Bold)
            Text(facts(context, episode, withShow = false, withDate = true), maxLines = 1, overflow = TextOverflow.Ellipsis,
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        EpisodeMenu(model, bridge, episode, menu) { menu = false }
    }
}

/** An episode in a list: its picture, title and facts; a tap plays it, a long press offers the rest. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun EpisodeRow(model: RufinConnection, bridge: AndroidPodcasts, player: PlayerConnection, episode: EpisodeView, withShow: Boolean) {
    val context = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(Modifier.fillMaxWidth().combinedClickable(onClick = { model.runAction { bridge.play(episode.key) } }, onLongClick = { menu = true })
            .padding(horizontal = 16.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            PodcastCover(episode.artworkBinding, player, ROW_COVER)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(episode.title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall,
                    color = if (episode.playing) MaterialTheme.colorScheme.primary
                        else if (episode.played) MaterialTheme.colorScheme.onSurfaceVariant else LocalContentColor.current)
                Text(facts(context, episode, withShow, withDate = true), maxLines = 1, overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (episode.positionMillis > 0 && !episode.played && episode.durationMillis > 0)
                    LinearProgressIndicator({ (episode.positionMillis.toFloat() / episode.durationMillis).coerceIn(0f, 1f) },
                        Modifier.fillMaxWidth().padding(top = 4.dp), drawStopIndicator = {})
            }
            val percent = episode.downloadPercent
            if (percent != null) CircularProgressIndicator({ percent.toInt() / 100f }, Modifier.size(20.dp), strokeWidth = 2.dp)
            else if (episode.downloaded) RufinIcon("rufin-download-symbolic", translate("Downloaded"), Modifier.size(20.dp),
                MaterialTheme.colorScheme.primary)
            if (episode.played) RufinIcon("rufin-object-select-symbolic", translate("Played"), Modifier.size(20.dp),
                MaterialTheme.colorScheme.primary)
        }
        EpisodeMenu(model, bridge, episode, menu) { menu = false }
    }
}

/** A long press on an episode: Play, Mark as played or unplayed, Share, Go to show. */
@Composable
private fun EpisodeMenu(model: RufinConnection, bridge: AndroidPodcasts, episode: EpisodeView, open: Boolean, onDismiss: () -> Unit) {
    val context = LocalContext.current
    DropdownMenu(open, onDismiss) {
        DropdownMenuItem(text = { Text(translate("Play")) }, onClick = { onDismiss(); model.runAction { bridge.play(episode.key) } })
        DropdownMenuItem(text = { Text(translate(if (episode.played) "Mark as unplayed" else "Mark as played")) },
            onClick = { onDismiss(); model.runAction { bridge.setPlayed(episode.key, !episode.played) } })
        if (episode.downloaded) DropdownMenuItem(text = { Text(translate("Remove download")) },
            onClick = { onDismiss(); bridge.removeDownload(episode.key) })
        else if (episode.downloadPercent == null) DropdownMenuItem(text = { Text(translate("Download")) },
            onClick = { onDismiss(); model.runAction { bridge.download(episode.key) } })
        bridge.episodeLink(episode.key)?.let { link ->
            DropdownMenuItem(text = { Text(translate("Share")) }, onClick = { onDismiss(); share(context, episode.title, link) })
        }
        DropdownMenuItem(text = { Text(translate("Go to show")) },
            onClick = { onDismiss(); model.browse.openRoute(Route.PodcastShow(episode.feedUrl), episode.showTitle) })
    }
}

@Composable
private fun ShowTile(title: String, detail: String, unplayed: UInt, binding: ByteArray?, player: PlayerConnection, onClick: () -> Unit) {
    Column(Modifier.width(SHOW_SIZE).clip(CoverShape).clickable(onClick = onClick).padding(bottom = 4.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Box {
            PodcastCover(binding, player, SHOW_SIZE, square = true)
            if (unplayed > 0u) Badge(Modifier.align(Alignment.TopEnd).padding(8.dp)) { Text(if (unplayed > 99u) "99+" else "$unplayed") }
        }
        Text(title, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.Bold)
        if (detail.isNotEmpty()) Text(detail, maxLines = 1, overflow = TextOverflow.Ellipsis,
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** A show's or an episode's picture; one without shows the microphone on the fallback tile. */
@Composable
private fun PodcastCover(binding: ByteArray?, player: PlayerConnection, size: Dp, square: Boolean = false) {
    val cover = rememberArtwork(binding, player, with(LocalDensity.current) { size.roundToPx() })
    val shape = if (square) RoundedCornerShape(12.dp) else CoverShape
    if (cover.image == null && cover.missing) Box(Modifier.size(size).clip(shape)
        .background(MaterialTheme.colorScheme.onSurface.copy(alpha = .11f)), contentAlignment = Alignment.Center) {
        RufinIcon("rufin-podcast-symbolic", null, Modifier.size(size / 2), MaterialTheme.colorScheme.onSurfaceVariant)
    } else Artwork(cover, Modifier.size(size), shape = shape)
}

@Composable
private fun SectionHeading(text: String) {
    Text(text, Modifier.padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 10.dp),
        style = MaterialTheme.typography.titleLarge, fontWeight = FontWeight.Bold)
}

/** "3 Nov 2026 · 1 h 5 min", or "… · 12 min left" part way through. */
private fun facts(context: Context, episode: EpisodeView, withShow: Boolean, withDate: Boolean): String {
    val parts = mutableListOf<String>()
    if (withShow) parts += episode.showTitle
    if (withDate && episode.published > 0) parts += DateFormat.getMediumDateFormat(context).format(java.util.Date(episode.published))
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
            PodcastCover(offer.artworkBinding, player, ROW_COVER)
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

/** muSE: Downloads: Download new episodes, Delete played downloads, where they go (the phone, or the SD card
 *  when there is one: the app's own folder on it, which needs no permission), and what is kept. */
@Composable
private fun DownloadsSection(bridge: AndroidPodcasts, version: Long) {
    val context = LocalContext.current
    val settings = remember(version) { bridge.downloadSettings() }
    val usage = remember(version) { bridge.downloadUsage() }
    // The app's own folders: the first is the phone's; any after it are on removable storage.
    val sdCard = remember { context.getExternalFilesDirs(null).drop(1).firstOrNull { it != null }?.resolve("podcasts") }
    Column(Modifier.fillMaxWidth().padding(top = 24.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(translate("Downloads"), style = MaterialTheme.typography.titleSmall)
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(translate("Download new episodes"), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Switch(settings.downloadNew, { bridge.setDownloadSettings(settings.copy(downloadNew = it)) })
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(translate("Delete played downloads"), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            Switch(settings.deletePlayed, { bridge.setDownloadSettings(settings.copy(deletePlayed = it)) })
        }
        if (sdCard != null) Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(translate("Keep on"), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            FilterChip(settings.folder.isEmpty(), { bridge.setDownloadSettings(settings.copy(folder = "")) },
                label = { Text(translate("Phone")) })
            FilterChip(settings.folder == sdCard.path, { bridge.setDownloadSettings(settings.copy(folder = sdCard.path)) },
                label = { Text(translate("SD card")) })
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            val size = if (usage.bytes >= 1_000_000_000uL) "%.1f GB".format(usage.bytes.toDouble() / 1e9)
                else "${usage.bytes / 1_000_000uL} MB"
            Text("${usage.episodes} ${translate("episodes kept")} · $size", Modifier.weight(1f),
                style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            if (usage.episodes > 0u) TextButton({ bridge.removeAllDownloads() }) {
                Text(translate("Remove all"), color = MaterialTheme.colorScheme.error)
            }
        }
    }
}
