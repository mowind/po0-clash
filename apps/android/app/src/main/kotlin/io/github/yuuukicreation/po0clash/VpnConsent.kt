package io.github.yuuukicreation.po0clash

import android.app.Activity

internal enum class VpnConsentOutcome { START, REPORT_DENIED, IGNORE }

internal const val VPN_CONSENT_TIMEOUT_MS = 5 * 60 * 1000L

internal fun isVpnConsentFresh(awaitingConsent: Boolean, elapsedMs: Long): Boolean =
    awaitingConsent && elapsedMs in 0L..VPN_CONSENT_TIMEOUT_MS

internal fun classifyVpnConsent(
    resultCode: Int,
    awaitingConsent: Boolean,
    elapsedMs: Long,
): VpnConsentOutcome = when {
    !isVpnConsentFresh(awaitingConsent, elapsedMs) -> VpnConsentOutcome.IGNORE
    resultCode == Activity.RESULT_OK -> VpnConsentOutcome.START
    resultCode == Activity.RESULT_CANCELED -> VpnConsentOutcome.REPORT_DENIED
    else -> VpnConsentOutcome.IGNORE
}
