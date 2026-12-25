package io.github.yuuukicreation.po0clash.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.yuuukicreation.po0clash.R
import io.github.yuuukicreation.po0clash.core.ShareLinkItem
import io.github.yuuukicreation.po0clash.core.ShareLinkReview
import io.github.yuuukicreation.po0clash.core.ShareLinkRisk
import java.util.Locale

internal val ShareLinkReview.warningCount: Int
    get() = items.sumOf { it.risks.size }

internal val ShareLinkReview.canImport: Boolean
    get() = validCount > 0u

internal fun shareLinkDetailLines(item: ShareLinkItem): List<String> = buildList {
    add(item.scheme.uppercase(Locale.ROOT))
    if (item.transport.isNotBlank()) add(item.transport)
    if (item.host.isNotBlank()) add(item.host + ":" + item.port)
    if (item.sni.isNotBlank()) add("SNI " + item.sni)
    if (item.obfs.isNotBlank()) add("OBFS " + item.obfs)
    if (item.look.isNotBlank()) add("LOOK " + item.look)
}

@Composable
fun ColumnScope.ShareLinkPreviewSheet(review: ShareLinkReview, onConfirm: () -> Unit) {
    val sheets = LocalSheets.current
    val colors = palette
    SheetTitle(stringResource(R.string.share_link_preview_title))
    Text(
        stringResource(R.string.share_link_preview_summary, review.items.size),
        style = MaterialTheme.typography.bodyMedium,
        color = colors.ink2,
    )
    if (review.warningCount > 0) {
        Text(
            stringResource(R.string.share_link_preview_warnings, review.warningCount),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.bad,
        )
    }
    if (review.fromBase64) {
        Text(stringResource(R.string.share_link_preview_from_base64), style = MaterialTheme.typography.bodySmall, color = colors.ink2)
    }
    if (review.items.isEmpty()) {
        Text(stringResource(R.string.share_link_preview_none), style = MaterialTheme.typography.bodyMedium, color = colors.bad)
    } else {
        SheetBody {
            Column(
                Modifier.fillMaxWidth().padding(vertical = 4.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                review.items.forEach { item ->
                    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        val label = item.name.ifBlank { stringResource(R.string.share_link_preview_unnamed) }
                        Text(
                            item.index.toString() + ". " + label,
                            style = MaterialTheme.typography.bodyLarge,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val details = shareLinkDetailLines(item)
                        if (details.isEmpty()) {
                            Text(
                                stringResource(R.string.share_link_preview_unknown),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.ink2,
                            )
                        } else {
                            Column(verticalArrangement = Arrangement.spacedBy(1.dp)) {
                                details.forEach { line ->
                                    Text(line, style = MaterialTheme.typography.bodySmall, color = colors.ink2)
                                }
                            }
                        }
                        item.risks.forEach { risk ->
                            Text(
                                stringResource(
                                    when (risk) {
                                        ShareLinkRisk.NO_TLS -> R.string.share_link_preview_no_tls
                                        ShareLinkRisk.SKIPPED_CERT_CHECK -> R.string.share_link_preview_skip_verify
                                        ShareLinkRisk.NO_SNI -> R.string.share_link_preview_no_sni
                                        ShareLinkRisk.UNPARSED -> R.string.share_link_preview_unparsed
                                    },
                                ),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.bad,
                            )
                        }
                    }
                }
            }
        }
    }
    Text(stringResource(R.string.share_link_preview_secret_notice), style = MaterialTheme.typography.bodySmall, color = colors.ink2)
    SheetButtons(
        stringResource(R.string.share_link_preview_import),
        enabled = review.canImport,
        onCancel = sheets::dismiss,
    ) {
        sheets.dismiss()
        onConfirm()
    }
}

fun showShareLinkPreview(sheets: Sheets, review: ShareLinkReview, onConfirm: () -> Unit) {
    sheets.show { ShareLinkPreviewSheet(review, onConfirm) }
}

/** Preview is redacted, so the raw input is still what the confirmed import hands to the core. */
fun showShareLinkImport(sheets: Sheets, vm: AppViewModel, title: String, placeholder: String, confirm: String) {
    sheets.show {
        TextSheet(title, placeholder, multiline = true, confirm = confirm) { text, _ ->
            showShareLinkPreview(sheets, vm.previewShareLinks(text)) { vm.importLinks(text) }
        }
    }
}
