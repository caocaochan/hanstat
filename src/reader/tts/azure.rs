//! Azure AI Speech text to speech over its REST API: one request per
//! sentence, MP3 back. The key goes in `Ocp-Apim-Subscription-Key` (bearer
//! tokens last ten minutes and only add a request).
//!
//! <https://learn.microsoft.com/azure/ai-services/speech-service/rest-text-to-speech>

use std::time::Duration;

pub use hanstat_reading_core::audio::{
    AZURE_FORMAT as FORMAT, AzureFail as Fail, AzureVoice as Voice, AzureVoiceTag as VoiceTag,
    available_azure_voices as available_voices, available_azure_voices_for as available_voices_for,
    azure_billed as billed, azure_ssml as ssml, classify_azure_status,
    valid_azure_region as valid_region,
};

pub struct Azure {
    agent: ureq::Agent,
    region: String,
    key: String,
}

impl Azure {
    pub fn new(region: &str, key: &str) -> Azure {
        let agent = ureq::Agent::config_builder()
            .https_only(true)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(60)))
            .http_status_as_error(false)
            .user_agent(concat!("hanstat/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Azure {
            agent,
            region: region.trim().to_owned(),
            key: key.trim().to_owned(),
        }
    }

    fn host(&self) -> Result<String, Fail> {
        if !valid_region(&self.region) {
            return Err(Fail::Refused(format!(
                "“{}” isn't an Azure region name (such as eastus or westeurope)",
                self.region
            )));
        }
        Ok(format!("https://{}.tts.speech.microsoft.com", self.region))
    }

    fn net(e: ureq::Error) -> Fail {
        match e {
            ureq::Error::HostNotFound => {
                Fail::Other("Azure can't be reached: no network, or a wrong region".to_owned())
            }
            ureq::Error::Timeout(_) => Fail::Other("Azure took too long to answer".to_owned()),
            e => Fail::Other(format!("Azure can't be reached: {e}")),
        }
    }

    fn status(status: u16, body: &str, retry_after: Option<Duration>) -> Fail {
        classify_azure_status(status, body, retry_after)
    }

    /// `text` read by `voice`, as MP3 ([`FORMAT`]).
    pub fn synth(&self, text: &str, voice: &str, rate: i32) -> Result<Vec<u8>, Fail> {
        let url = format!("{}/cognitiveservices/v1", self.host()?);
        let mut resp = self
            .agent
            .post(&url)
            .header("Ocp-Apim-Subscription-Key", &self.key)
            .header("Content-Type", "application/ssml+xml")
            .header("X-Microsoft-OutputFormat", FORMAT)
            .send(ssml(text, voice, rate))
            .map_err(Self::net)?;
        let status = resp.status().as_u16();
        if status != 200 {
            let retry = resp
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .map(Duration::from_secs);
            let body = resp.body_mut().read_to_string().unwrap_or_default();
            return Err(Self::status(status, &body, retry));
        }
        let audio = resp
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_vec()
            .map_err(Self::net)?;
        if audio.is_empty() {
            return Err(Fail::Other("Azure sent no audio".to_owned()));
        }
        Ok(audio)
    }

    /// Every voice of the region.
    pub fn voices(&self) -> Result<Vec<Voice>, Fail> {
        let url = format!("{}/cognitiveservices/voices/list", self.host()?);
        let mut resp = self
            .agent
            .get(&url)
            .header("Ocp-Apim-Subscription-Key", &self.key)
            .call()
            .map_err(Self::net)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(16 << 20)
            .read_to_string()
            .map_err(Self::net)?;
        if status != 200 {
            return Err(Self::status(status, &body, None));
        }
        serde_json::from_str(&body).map_err(|e| Fail::Other(format!("Azure's voice list: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssml_escapes_and_names_the_language() {
        let s = ssml("“你好”<b>&'", "zh-CN-henan-YundengNeural", 0);
        assert_eq!(
            s,
            "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='zh-CN-henan'>\
             <voice name='zh-CN-henan-YundengNeural'>“你好”&lt;b&gt;&amp;&apos;</voice></speak>"
        );
        let s = ssml("好", "zh-TW-HsiaoChenNeural", -20);
        assert!(s.contains("<prosody rate='-20%'>好</prosody>"));
        assert!(ssml("好", "zh-CN-XiaoxiaoNeural", 15).contains("rate='+15%'"));
    }

    #[test]
    fn billing_counts_hanzi_twice() {
        assert_eq!(billed("你好，ab", 0), 2 + 2 + 1 + 1 + 1);
        assert!(billed("你好", 10) > billed("你好", 0));
    }

    #[test]
    fn regions() {
        assert!(valid_region("westeurope"));
        assert!(valid_region("eastus2"));
        assert!(!valid_region("evil.com/x"));
        assert!(!valid_region(""));
        assert!(!valid_region("EastUS"));
    }

    #[test]
    fn voice_filter() {
        let v = |name: &str, locale: &str, locale_name: &str, ty: &str, status: &str| Voice {
            short_name: name.into(),
            locale: locale.into(),
            locale_name: locale_name.into(),
            voice_type: ty.into(),
            status: status.into(),
            ..Voice::default()
        };
        let all = vec![
            v(
                "en-US-JennyNeural",
                "en-US",
                "English (United States)",
                "Neural",
                "GA",
            ),
            v(
                "zh-TW-HsiaoChenNeural",
                "zh-TW",
                "Chinese (Taiwanese Mandarin, Traditional)",
                "Neural",
                "GA",
            ),
            v(
                "zh-CN-YunxiNeural",
                "zh-CN",
                "Chinese (Mandarin, Simplified)",
                "Neural",
                "GA",
            ),
            v(
                "zh-CN-OldStandard",
                "zh-CN",
                "Chinese (Mandarin, Simplified)",
                "Standard",
                "GA",
            ),
            v(
                "zh-CN-GoneNeural",
                "zh-CN",
                "Chinese (Mandarin, Simplified)",
                "Neural",
                "Deprecated",
            ),
            v(
                "zh-CN-NewNeural",
                "zh-CN",
                "Chinese (Mandarin, Simplified)",
                "Neural",
                "Preview",
            ),
            v(
                "wuu-CN-XiaotongNeural",
                "wuu-CN",
                "Chinese (Wu, Simplified)",
                "Neural",
                "GA",
            ),
            v(
                "zh-CN-XiaoxiaoNeural",
                "zh-CN",
                "Chinese (Mandarin, Simplified)",
                "Neural",
                "GA",
            ),
        ];
        let names: Vec<String> = available_voices(all, false)
            .into_iter()
            .map(|v| v.short_name)
            .collect();
        assert_eq!(
            names,
            [
                "zh-CN-XiaoxiaoNeural",
                "zh-CN-YunxiNeural",
                "zh-TW-HsiaoChenNeural",
                "wuu-CN-XiaotongNeural"
            ]
        );
    }
}
