// muSE additions to Rufin. Copyright (C) 2026 Cappy June. Licensed GPL-3.0-or-later.
package app.rufin.rufin.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance

/** muSE's colours, one per letter of the wordmark (m blue, u green, S amber, E red) and Jellyfin's purple,
 *  as muSE's tab icons wear them. A light theme takes deeper shades so they hold their contrast. */
internal enum class MuseColour(private val dark: Long, private val light: Long) {
    Blue(0xFF4DA6F5, 0xFF315ABE),
    Green(0xFF66BB6A, 0xFF2E7D32),
    Amber(0xFFFFB74D, 0xFFE08E0B),
    Red(0xFFEF7061, 0xFFC0392B),
    Purple(0xFFB57BE0, 0xFF7B3F9E);

    @Composable
    fun color(): Color = Color(if (MaterialTheme.colorScheme.surface.luminance() < 0.5f) dark else light)
}
