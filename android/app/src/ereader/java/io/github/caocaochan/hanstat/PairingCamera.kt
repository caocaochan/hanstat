package io.github.caocaochan.hanstat

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect

/**
 * E-Reader build stub: CameraX and ZXing are stripped from the `ereader` flavor.
 * LAN pairing uses the copied/typed pairing code instead.
 */
@Composable
internal fun PairingCamera(onCode: (String) -> Unit, onError: (String) -> Unit) {
    LaunchedEffect(Unit) {
        onError("QR camera scanning is disabled in the E-Ink build. Type the 3-word pairing code instead.")
    }
}
