// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.
package app.rufin.rufin.ui

import android.content.Context
import android.content.res.AssetManager
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.Font
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontVariation
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.rufin.rufin.R
import app.rufin.rufin.core.translate

/**
 * muSE's own look on top of Rufin's themes, kept per phone as muSE kept it: the typeface, and pure
 * black for a dark theme. Fonts bundled under the SIL Open Font License (texts in assets/licenses):
 * Google Sans Flex with its roundness axis up (muSE's default), XMind's NeverMind (Rounded, and Compact,
 * the face of muSE on the handheld) and Lexend. Adwaita Sans is Rufin's own.
 */
internal enum class MuseFont(val label: String) {
    GoogleRounded("Google Sans Rounded"),
    NeverMindRounded("NeverMind Rounded"),
    NeverMind("NeverMind (muSE)"),
    Lexend("Lexend"),
    Adwaita("Adwaita Sans (Rufin)"),
    System("System"),
}

internal object MuseLook {
    private const val PREFS = "muse_look"
    private var loaded = false
    var font by mutableStateOf(MuseFont.GoogleRounded)
        private set
    var pureBlack by mutableStateOf(false)
        private set

    fun load(context: Context) {
        if (loaded) return
        loaded = true
        val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        font = prefs.getString("font", null)?.let { name -> MuseFont.entries.find { it.name == name } } ?: MuseFont.GoogleRounded
        pureBlack = prefs.getBoolean("pure_black", false)
    }

    fun setFont(context: Context, value: MuseFont) {
        font = value
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("font", value.name).apply()
    }

    fun setPureBlack(context: Context, value: Boolean) {
        pureBlack = value
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putBoolean("pure_black", value).apply()
    }
}

// Variable fonts load from assets, not res/font: Android caches resource fonts by ID, so every weight of
// one variable file came back as whichever loaded first (as muSE found).
private fun variable(assets: AssetManager, file: String, weights: List<Int>, extra: List<FontVariation.Setting> = emptyList()) =
    FontFamily(weights.map { weight ->
        Font(file, assets, FontWeight(weight),
            variationSettings = FontVariation.Settings(*(listOf(FontVariation.weight(weight)) + extra).toTypedArray()))
    })

private val families = mutableMapOf<MuseFont, FontFamily>()

/** The family for `font`; None keeps the one Rufin's theme gives. */
internal fun museFontFamily(font: MuseFont, assets: AssetManager): FontFamily? = when (font) {
    MuseFont.Adwaita -> null
    MuseFont.System -> FontFamily.Default
    else -> families.getOrPut(font) {
        when (font) {
            MuseFont.GoogleRounded -> variable(assets, "fonts/google_sans_flex.ttf", listOf(400, 500, 600, 700, 800),
                listOf(FontVariation.Setting("ROND", 100f)))
            MuseFont.Lexend -> variable(assets, "fonts/lexend.ttf", listOf(400, 500, 600, 700, 800))
            MuseFont.NeverMindRounded -> FontFamily(
                Font(R.font.nevermind_rounded_regular, FontWeight.Normal), Font(R.font.nevermind_rounded_medium, FontWeight.Medium),
                Font(R.font.nevermind_rounded_semibold, FontWeight.SemiBold), Font(R.font.nevermind_rounded_bold, FontWeight.Bold))
            else -> FontFamily(
                Font(R.font.nevermind_compact_regular, FontWeight.Normal), Font(R.font.nevermind_compact_medium, FontWeight.Medium),
                Font(R.font.nevermind_compact_semibold, FontWeight.SemiBold), Font(R.font.nevermind_compact_bold, FontWeight.Bold))
        }
    }
}

/** `base` in `family`, every style of it. */
internal fun Typography.inFamily(family: FontFamily): Typography {
    fun TextStyle.set() = copy(fontFamily = family, letterSpacing = 0.sp)
    return Typography(displayLarge = displayLarge.set(), displayMedium = displayMedium.set(), displaySmall = displaySmall.set(),
        headlineLarge = headlineLarge.set(), headlineMedium = headlineMedium.set(), headlineSmall = headlineSmall.set(),
        titleLarge = titleLarge.set(), titleMedium = titleMedium.set(), titleSmall = titleSmall.set(),
        bodyLarge = bodyLarge.set(), bodyMedium = bodyMedium.set(), bodySmall = bodySmall.set(),
        labelLarge = labelLarge.set(), labelMedium = labelMedium.set(), labelSmall = labelSmall.set())
}

/** A dark scheme made pure black: the window, the page and the lowest boxes, for OLED screens. */
internal fun ColorScheme.pureBlack(): ColorScheme =
    copy(background = Color.Black, surface = Color.Black, surfaceContainerLowest = Color.Black, surfaceContainerLow = Color.Black)

/** muSE's options on the Theme page: Font and Pure black. */
@Composable
internal fun MuseLookSettings(context: Context) {
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(translate("Font"), Modifier.padding(start = 12.dp), style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.primary)
        Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            MuseFont.entries.forEach { choice ->
                val family = museFontFamily(choice, context.assets)
                FilterChip(MuseLook.font == choice, { MuseLook.setFont(context, choice) },
                    label = { Text(translate(choice.label), fontFamily = family) })
            }
        }
        ListItem(headlineContent = { Text(translate("Pure black")) },
            supportingContent = { Text(translate("A dark theme in true black, for OLED screens")) },
            trailingContent = { Switch(MuseLook.pureBlack, { MuseLook.setPureBlack(context, it) }) },
            colors = ListItemDefaults.colors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            modifier = Modifier.padding(top = 4.dp))
    }
}
