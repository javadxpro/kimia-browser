package org.kimia.browser.ui.qr

import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color as AndroidColor
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.QrCode
import androidx.compose.material.icons.filled.QrCodeScanner
import androidx.compose.material.icons.filled.Save
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.google.zxing.BarcodeFormat
import com.google.zxing.qrcode.QRCodeWriter
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.kimia.browser.R
import org.kimia.browser.core.qr.QrUtils
import org.kimia.browser.ui.browser.BrowserViewModel
import org.kimia.browser.ui.components.KimiaIconButton
import org.kimia.browser.util.AppIntents
import java.io.File
import java.io.FileOutputStream

/** Scanner screen: camera permission is requested by the scanner activity only. */
@Composable
fun QrScanScreen(
    vm: BrowserViewModel,
    onBack: () -> Unit,
    onOpenUrl: (String) -> Unit
) {
    val context = LocalContext.current
    val activity = context as? Activity
    var payload by remember { mutableStateOf<QrUtils.Payload?>(null) }
    val scope = rememberCoroutineScope()

    val scanLauncher = rememberLauncherForActivityResult(ScanContract()) { result ->
        val contents = result?.contents
        if (!contents.isNullOrBlank()) {
            payload = QrUtils.classify(contents)
        }
    }

    fun launchScan() {
        val options = ScanOptions().apply {
            setDesiredBarcodeFormats(ScanOptions.QR_CODE)
            setPrompt(context.getString(R.string.scan_qr))
            setBeepEnabled(false)
            setOrientationLocked(true)
            setCaptureActivity(CaptureActivity::class.java)
        }
        scanLauncher.launch(options)
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Text(
                stringResource(R.string.scan_qr),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
        }

        Column(
            Modifier.fillMaxSize().padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.Center
        ) {
            Icon(Icons.Filled.QrCodeScanner, contentDescription = null, Modifier.size(84.dp), tint = MaterialTheme.colorScheme.primary)
            Spacer(Modifier.height(18.dp))
            Text(
                stringResource(R.string.camera_permission_needed),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
            Spacer(Modifier.height(24.dp))
            Button(onClick = { launchScan() }) {
                Icon(Icons.Filled.QrCodeScanner, contentDescription = null)
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.scan_qr))
            }
            Spacer(Modifier.height(12.dp))
            Text(
                "zxing-android-embedded scanner activity",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
    }

    payload?.let { result ->
        val rawText = when (result) {
            is QrUtils.Payload.Url -> result.url
            is QrUtils.Payload.Text -> result.text
            is QrUtils.Payload.Phone -> result.number
            is QrUtils.Payload.Sms -> result.number
            is QrUtils.Payload.Email -> result.address
            is QrUtils.Payload.Wifi -> result.ssid
            is QrUtils.Payload.Geo -> "${result.latitude}, ${result.longitude}"
        }
        AlertDialog(
            onDismissRequest = { payload = null },
            title = { Text(stringResource(R.string.qr_result)) },
            text = {
                Column {
                    Text(QrUtils.describe(result), style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.primary)
                    Spacer(Modifier.height(8.dp))
                    Text(rawText, style = MaterialTheme.typography.bodyMedium, maxLines = 6, overflow = TextOverflow.Ellipsis)
                    when (result) {
                        is QrUtils.Payload.Wifi -> {
                            Spacer(Modifier.height(10.dp))
                            Text(
                                "Network: ${result.ssid}\nSecurity: ${result.security}" +
                                    (result.password?.let { "\nPassword: $it" } ?: "") +
                                    "\n\nAndroid cannot join this network automatically from a browser. Copy the password and join from Android Settings → Network.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        is QrUtils.Payload.Sms -> if (result.body.isNotBlank()) {
                            Spacer(Modifier.height(8.dp))
                            Text(result.body, style = MaterialTheme.typography.bodySmall, maxLines = 4, overflow = TextOverflow.Ellipsis)
                        }
                        else -> {}
                    }
                }
            },
            confirmButton = {
                when (result) {
                    is QrUtils.Payload.Url -> TextButton(onClick = { payload = null; onOpenUrl(result.url) }) {
                        Text(stringResource(R.string.open_link))
                    }
                    is QrUtils.Payload.Phone -> TextButton(onClick = { AppIntents.dial(context, result.number); payload = null }) {
                        Text(stringResource(R.string.open_link))
                    }
                    is QrUtils.Payload.Sms -> TextButton(onClick = { AppIntents.sendSms(context, result.number, result.body); payload = null }) {
                        Text(stringResource(R.string.open_link))
                    }
                    is QrUtils.Payload.Email -> TextButton(onClick = { AppIntents.sendEmail(context, result.address, result.subject, result.body); payload = null }) {
                        Text(stringResource(R.string.open_link))
                    }
                    is QrUtils.Payload.Geo -> TextButton(onClick = { AppIntents.openMaps(context, result.latitude, result.longitude, result.query); payload = null }) {
                        Text(stringResource(R.string.open_link))
                    }
                    else -> TextButton(onClick = { payload = null }) { Text(stringResource(R.string.ok)) }
                }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = {
                        AppIntents.copyToClipboard(context, "QR", rawText)
                        payload = null
                    }) { Text(stringResource(R.string.copy_text)) }
                    TextButton(onClick = { payload = null }) { Text(stringResource(R.string.cancel)) }
                }
            }
        )
    }
    @Suppress("unused") val unusedActivity = activity
    @Suppress("unused") val unusedScope = scope
    @Suppress("unused") val unusedIntentClass = Intent::class
}

/** Custom capture activity kept in the app module so the scanner theme is explicit. */
class CaptureActivity : com.journeyapps.barcodescanner.CaptureActivity()

@Composable
fun QrCreateScreen(
    vm: BrowserViewModel,
    initialUrl: String,
    onBack: () -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var mode by remember { mutableStateOf(0) } // 0 URL, 1 Text, 2 Wi-Fi
    var text by remember(initialUrl) { mutableStateOf(initialUrl) }
    var wifiSsid by remember { mutableStateOf("") }
    var wifiPassword by remember { mutableStateOf("") }
    var wifiSecurity by remember { mutableStateOf("WPA") }
    var wifiHidden by remember { mutableStateOf(false) }
    var bitmap by remember { mutableStateOf<Bitmap?>(null) }
    var showInvalid by remember { mutableStateOf(false) }

    fun generate() {
        val content = when (mode) {
            0 -> QrUtils.qrContentForUrl(text)
            1 -> QrUtils.qrContentForText(text)
            else -> QrUtils.qrContentForWifi(wifiSsid, wifiSecurity, wifiPassword.takeIf { it.isNotEmpty() }, wifiHidden)
        }
        if (content == null) {
            showInvalid = true
            bitmap = null
            return
        }
        showInvalid = false
        bitmap = runCatching { encodeQr(content, 640) }.getOrNull()
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            KimiaIconButton(Icons.AutoMirrored.Filled.ArrowBack, stringResource(R.string.back), onBack)
            Text(
                stringResource(R.string.create_qr),
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.Bold,
                modifier = Modifier.weight(1f).padding(start = 4.dp)
            )
            Icon(Icons.Filled.QrCode, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.padding(end = 12.dp))
        }

        LazyColumn(
            Modifier.fillMaxSize().padding(horizontal = 16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp)
        ) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    listOf("URL", stringResource(R.string.title).let { "Text" }, "Wi-Fi").forEachIndexed { index, label ->
                        androidx.compose.material3.FilterChip(
                            selected = mode == index,
                            onClick = { mode = index; bitmap = null },
                            label = { Text(label) }
                        )
                    }
                }
            }
            when (mode) {
                0, 1 -> item {
                    OutlinedTextField(
                        value = text,
                        onValueChange = { text = it; bitmap = null },
                        label = { Text(if (mode == 0) stringResource(R.string.url) else stringResource(R.string.title)) },
                        modifier = Modifier.fillMaxWidth(),
                        minLines = if (mode == 0) 1 else 3
                    )
                }
                else -> item {
                    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        OutlinedTextField(value = wifiSsid, onValueChange = { wifiSsid = it; bitmap = null }, label = { Text("SSID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        OutlinedTextField(value = wifiPassword, onValueChange = { wifiPassword = it; bitmap = null }, label = { Text("Password") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            listOf("WPA", "WEP", "nopass").forEach { sec ->
                                androidx.compose.material3.FilterChip(
                                    selected = wifiSecurity == sec,
                                    onClick = { wifiSecurity = sec; bitmap = null },
                                    label = { Text(sec) }
                                )
                            }
                        }
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text("Hidden network", Modifier.weight(1f))
                            Switch(checked = wifiHidden, onCheckedChange = { wifiHidden = it; bitmap = null })
                        }
                    }
                }
            }
            item {
                Button(onClick = { generate() }, modifier = Modifier.fillMaxWidth()) {
                    Text(stringResource(R.string.create_qr))
                }
                if (showInvalid) {
                    Spacer(Modifier.height(8.dp))
                    Text(
                        if (mode == 2) "Enter a Wi-Fi network name." else "Enter a valid URL or text.",
                        color = MaterialTheme.colorScheme.error,
                        style = MaterialTheme.typography.bodySmall
                    )
                }
            }
            bitmap?.let { bmp ->
                item {
                    Card(shape = RoundedCornerShape(20.dp), modifier = Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(18.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            Image(
                                bmp.asImageBitmap(),
                                contentDescription = stringResource(R.string.create_qr),
                                modifier = Modifier.size(280.dp)
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                when (mode) {
                                    0 -> text
                                    2 -> wifiSsid
                                    else -> text.take(80)
                                },
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                }
                item {
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        OutlinedButton(
                            onClick = {
                                scope.launch {
                                    val file = saveBitmapToCache(context, bmp)
                                    if (file != null) {
                                        AppIntents.shareFile(context, file, "image/png")
                                    }
                                }
                            },
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(Icons.Filled.Share, contentDescription = null)
                            Spacer(Modifier.width(6.dp))
                            Text(stringResource(R.string.share_file))
                        }
                        OutlinedButton(
                            onClick = {
                                scope.launch {
                                    withContext(Dispatchers.IO) { saveBitmapToGallery(context, bmp) }
                                }
                            },
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(Icons.Filled.Save, contentDescription = null)
                            Spacer(Modifier.width(6.dp))
                            Text(stringResource(R.string.save))
                        }
                    }
                }
            }
            item { Spacer(Modifier.height(16.dp)) }
        }
    }
    @Suppress("unused") val unusedCopy = Icons.Filled.ContentCopy
    @Suppress("unused") val unusedBox = Box::class
}

private fun encodeQr(content: String, size: Int): Bitmap {
    val hints = mutableMapOf<com.google.zxing.EncodeHintType, Any>(
        com.google.zxing.EncodeHintType.CHARACTER_SET to "UTF-8",
        com.google.zxing.EncodeHintType.MARGIN to 2
    )
    val matrix = QRCodeWriter().encode(content, BarcodeFormat.QR_CODE, size, size, hints)
    val bitmap = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
    for (x in 0 until size) {
        for (y in 0 until size) {
            bitmap.setPixel(x, y, if (matrix.get(x, y)) AndroidColor.BLACK else AndroidColor.WHITE)
        }
    }
    return bitmap
}

private fun saveBitmapToCache(context: android.content.Context, bitmap: Bitmap): File? {
    return runCatching {
        val dir = File(context.cacheDir, "shared").apply { mkdirs() }
        val file = File(dir, "kimia-qr.png")
        FileOutputStream(file).use { out -> bitmap.compress(Bitmap.CompressFormat.PNG, 100, out) }
        file
    }.getOrNull()
}

private fun saveBitmapToGallery(context: android.content.Context, bitmap: Bitmap): Uri? {
    val values = ContentValues().apply {
        put(MediaStore.Images.Media.DISPLAY_NAME, "kimia-qr-${System.currentTimeMillis()}.png")
        put(MediaStore.Images.Media.MIME_TYPE, "image/png")
        put(MediaStore.Images.Media.RELATIVE_PATH, Environment.DIRECTORY_PICTURES + "/KIMIA")
    }
    val uri = context.contentResolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values) ?: return null
    context.contentResolver.openOutputStream(uri)?.use { out ->
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
    }
    return uri
}
