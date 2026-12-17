use nsh_core::element::ImageSrc;
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg,
};

struct Site {
    hosts: &'static [&'static str],
    data: &'static [u8],
    tint: Option<u32>,
}

macro_rules! site {
    ($name:literal, $tint:expr, $($host:literal),+) => {
        Site {
            hosts: &[$($host),+],
            data: include_bytes!(concat!("../../assets/marks/", $name, ".svg")),
            tint: $tint,
        }
    };
}

macro_rules! mark {
    ($file:literal, $tint:expr, $($host:literal),+ $(,)?) => {
        Site {
            hosts: &[$($host),+],
            data: include_bytes!(concat!("../../assets/marks/", $file)),
            tint: $tint,
        }
    };
}

const SITES: &[Site] = &[
    mark!(
        "web/workbuddy.svg",
        None,
        "workbuddy.qq.com",
        "workbuddy.cn"
    ),
    mark!(
        "web/codebuddy.svg",
        None,
        "codebuddy.cn",
        "codebuddy.qq.com",
        "codebuddy.ai"
    ),
    mark!("qq.png", None, "qq.com", "qzone.com"),
    mark!("web/qqmusic.png", None, "y.qq.com", "qqmusic.qq.com"),
    Site {
        hosts: &["work.weixin.qq.com", "wxwork.qq.com", "wecom.work"],
        data: include_bytes!("../../assets/marks/wecom.ico"),
        tint: None,
    },
    Site {
        hosts: &["wx.qq.com", "weixin.qq.com", "wechat.com", "weixin.com"],
        data: include_bytes!("../../assets/marks/wechat.svg"),
        tint: Some(0x07c160),
    },
    Site {
        hosts: &[
            "feishu.cn",
            "feishucdn.com",
            "larksuite.com",
            "larkoffice.com",
        ],
        data: include_bytes!("../../assets/marks/feishu.ico"),
        tint: None,
    },
    Site {
        hosts: &["x.com", "twitter.com", "twimg.com", "t.co"],
        data: include_bytes!("../../assets/marks/x.svg"),
        tint: Some(0x101114),
    },
    Site {
        hosts: &[
            "tencent.com",
            "tencent.cn",
            "tencentcloud.com",
            "qcloud.com",
            "qpic.cn",
        ],
        data: include_bytes!("../../assets/marks/tencent.png"),
        tint: None,
    },
    site!(
        "github",
        Some(0x18181b),
        "github.com",
        "githubusercontent.com",
        "githubassets.com",
        "ghcr.io"
    ),
    site!(
        "apple",
        Some(0x19191c),
        "apple.com",
        "icloud.com",
        "mzstatic.com"
    ),
    site!(
        "microsoft",
        None,
        "microsoft.com",
        "microsoftonline.com",
        "windows.net",
        "live.com"
    ),
    site!(
        "google",
        None,
        "google.com",
        "googleapis.com",
        "googleusercontent.com",
        "gstatic.com"
    ),
    site!(
        "youtube",
        Some(0xff0033),
        "youtube.com",
        "youtu.be",
        "ytimg.com",
        "googlevideo.com"
    ),
    site!(
        "wikipedia",
        Some(0x15161a),
        "wikipedia.org",
        "wikimedia.org"
    ),
    site!(
        "openai",
        Some(0x101414),
        "openai.com",
        "chatgpt.com",
        "oaistatic.com",
        "oaiusercontent.com"
    ),
    site!("telegram", Some(0x299ed9), "telegram.org", "t.me"),
    site!(
        "cloudflare",
        Some(0xf48120),
        "cloudflare.com",
        "cloudflare.net"
    ),
    site!(
        "netflix",
        Some(0xe50914),
        "netflix.com",
        "nflxvideo.net",
        "nflximg.net",
        "nflxso.net",
        "nflxext.com"
    ),
    site!(
        "discord",
        Some(0x5865f2),
        "discord.com",
        "discord.gg",
        "discordapp.com"
    ),
    site!(
        "reddit",
        Some(0xff4500),
        "reddit.com",
        "redd.it",
        "redditstatic.com"
    ),
    site!("spotify", Some(0x159447), "spotify.com", "scdn.co"),
    mark!(
        "simple/amazon.svg",
        Some(0xff9900),
        "amazon.com",
        "amazon.cn",
        "amazon.co.jp",
        "amazon.co.uk",
        "amazon.de",
        "amazon.fr",
        "amazon.it",
        "amazon.ca",
        "amazon.in",
        "amazon.com.au",
        "amazon.es",
        "media-amazon.com",
        "amazon-adsystem.com"
    ),
    mark!(
        "simple/amazonwebservices.svg",
        Some(0x232f3e),
        "aws.amazon.com",
        "aws.amazon.cn",
        "amazonaws.cn",
        "awsstatic.com",
        "amazonaws.com",
        "cloudfront.net"
    ),
    mark!(
        "simple/primevideo.svg",
        Some(0x1399ff),
        "primevideo.com",
        "amazonvideo.com"
    ),
    mark!(
        "simple/twitch.svg",
        Some(0x9146ff),
        "twitch.tv",
        "ttvnw.net",
        "jtvnw.net"
    ),
    mark!(
        "simple/meta.svg",
        Some(0x0866ff),
        "meta.com",
        "meta.ai",
        "metacdn.com"
    ),
    mark!(
        "simple/facebook.svg",
        Some(0x0866ff),
        "facebook.com",
        "fb.com",
        "fbcdn.net",
        "fbsbx.com"
    ),
    mark!(
        "simple/instagram.svg",
        Some(0xe4405f),
        "instagram.com",
        "cdninstagram.com"
    ),
    mark!(
        "simple/threads.svg",
        Some(0x111111),
        "threads.net",
        "threads.com"
    ),
    mark!(
        "simple/whatsapp.svg",
        Some(0x25d366),
        "whatsapp.com",
        "whatsapp.net",
        "wa.me"
    ),
    mark!("simple/messenger.svg", Some(0x0084ff), "messenger.com"),
    mark!(
        "simple/tiktok.svg",
        Some(0x111111),
        "tiktok.com",
        "tiktokcdn.com",
        "tiktokv.com",
        "douyin.com",
        "douyincdn.com",
        "douyinpic.com",
        "douyinvod.com",
        "iesdouyin.com"
    ),
    mark!(
        "simple/bytedance.svg",
        Some(0x325ab4),
        "bytedance.com",
        "byteimg.com",
        "bytedance.net",
        "toutiao.com",
        "snssdk.com"
    ),
    mark!(
        "simple/kuaishou.svg",
        Some(0xff4906),
        "kuaishou.com",
        "gifshow.com",
        "ksapisrv.com"
    ),
    mark!(
        "simple/bilibili.svg",
        Some(0x00a1d6),
        "bilibili.com",
        "bilivideo.com",
        "bilivideo.cn",
        "hdslb.com",
        "biliapi.net",
        "b23.tv"
    ),
    mark!(
        "simple/xiaohongshu.svg",
        Some(0xff2442),
        "xiaohongshu.com",
        "xhscdn.com",
        "xhslink.com"
    ),
    mark!(
        "simple/sinaweibo.svg",
        Some(0xe6162d),
        "weibo.com",
        "weibo.cn",
        "sinaimg.cn"
    ),
    mark!("simple/zhihu.svg", Some(0x0084ff), "zhihu.com", "zhimg.com"),
    mark!(
        "simple/douban.svg",
        Some(0x228b22),
        "douban.com",
        "doubanio.com"
    ),
    mark!(
        "simple/baidu.svg",
        Some(0x2932e1),
        "baidu.com",
        "bdstatic.com",
        "baidubce.com",
        "baidupcs.com",
        "baiducontent.com"
    ),
    mark!(
        "simple/taobao.svg",
        Some(0xff5000),
        "taobao.com",
        "tb.cn",
        "tmall.com"
    ),
    mark!(
        "simple/alibabadotcom.svg",
        Some(0xff6a00),
        "alibaba.com",
        "alibaba-inc.com",
        "1688.com",
        "alicdn.com",
        "aliexpress.com"
    ),
    mark!(
        "simple/alibabacloud.svg",
        Some(0xff6a00),
        "aliyun.com",
        "aliyuncs.com",
        "alibabacloud.com"
    ),
    mark!(
        "simple/alipay.svg",
        Some(0x1677ff),
        "alipay.com",
        "alipayobjects.com"
    ),
    mark!(
        "simple/meituan.svg",
        Some(0xffb000),
        "meituan.com",
        "dianping.com",
        "meituan.net"
    ),
    mark!(
        "simple/neteasecloudmusic.svg",
        Some(0xe60026),
        "music.163.com",
        "music.126.net"
    ),
    mark!(
        "simple/huawei.svg",
        Some(0xff0000),
        "huawei.com",
        "huawei.com.cn",
        "huawei.cn",
        "hicloud.com"
    ),
    mark!(
        "simple/xiaomi.svg",
        Some(0xff6900),
        "xiaomi.com",
        "mi.com",
        "miui.com",
        "mi-img.com"
    ),
    mark!("simple/oppo.svg", Some(0x2d683d), "oppo.com"),
    mark!("simple/vivo.svg", Some(0x415fff), "vivo.com.cn", "vivo.com"),
    mark!("simple/sony.svg", Some(0x111111), "sony.com", "sony.net"),
    mark!(
        "simple/samsung.svg",
        Some(0x1428a0),
        "samsung.com",
        "samsungcloud.com"
    ),
    mark!(
        "simple/steam.svg",
        Some(0x171a21),
        "steampowered.com",
        "steamcommunity.com",
        "steamstatic.com",
        "steamcontent.com",
        "steamserver.net",
        "steamgames.com"
    ),
    mark!(
        "simple/epicgames.svg",
        Some(0x222222),
        "epicgames.com",
        "unrealengine.com"
    ),
    mark!(
        "simple/riotgames.svg",
        Some(0xeb0029),
        "riotgames.com",
        "riotcdn.net",
        "leagueoflegends.com"
    ),
    mark!(
        "simple/playstation.svg",
        Some(0x003791),
        "playstation.com",
        "playstation.net"
    ),
    mark!(
        "simple/nintendo.svg",
        Some(0xe60012),
        "nintendo.com",
        "nintendo.co.jp",
        "nintendo.net"
    ),
    mark!(
        "simple/roblox.svg",
        Some(0x111111),
        "roblox.com",
        "rbxcdn.com"
    ),
    mark!("simple/ea.svg", Some(0xff4747), "ea.com", "origin.com"),
    mark!(
        "simple/soundcloud.svg",
        Some(0xff5500),
        "soundcloud.com",
        "sndcdn.com"
    ),
    mark!(
        "simple/youtubemusic.svg",
        Some(0xff0000),
        "music.youtube.com"
    ),
    mark!(
        "simple/vimeo.svg",
        Some(0x1ab7ea),
        "vimeo.com",
        "vimeocdn.com"
    ),
    mark!(
        "simple/pinterest.svg",
        Some(0xbd081c),
        "pinterest.com",
        "pinimg.com"
    ),
    mark!(
        "simple/snapchat.svg",
        Some(0xe5bb00),
        "snapchat.com",
        "sc-cdn.net"
    ),
    mark!("simple/signal.svg", Some(0x3a76f0), "signal.org"),
    mark!(
        "simple/line.svg",
        Some(0x00c300),
        "line.me",
        "line-apps.com",
        "line-scdn.net"
    ),
    mark!(
        "simple/slack.svg",
        Some(0x4a154b),
        "slack.com",
        "slack-edge.com"
    ),
    mark!(
        "simple/zoom.svg",
        Some(0x0b5cff),
        "zoom.us",
        "zoom.com",
        "zoomcdn.net"
    ),
    mark!(
        "simple/notion.svg",
        Some(0x111111),
        "notion.so",
        "notion.site",
        "notion.com"
    ),
    mark!(
        "simple/dropbox.svg",
        Some(0x0061ff),
        "dropbox.com",
        "dropboxapi.com",
        "dropboxusercontent.com"
    ),
    mark!(
        "simple/protonmail.svg",
        Some(0x6d4aff),
        "proton.me",
        "protonmail.com"
    ),
    mark!(
        "simple/gmail.svg",
        Some(0xea4335),
        "mail.google.com",
        "gmail.com"
    ),
    mark!("simple/googledrive.svg", Some(0x4285f4), "drive.google.com"),
    mark!("simple/googleplay.svg", Some(0x34a853), "play.google.com"),
    mark!("simple/googlemaps.svg", Some(0x4285f4), "maps.google.com"),
    mark!(
        "simple/googlechrome.svg",
        Some(0x4285f4),
        "chrome.google.com"
    ),
    mark!(
        "simple/googlegemini.svg",
        Some(0x8e75b2),
        "gemini.google.com",
        "aistudio.google.com",
        "generativelanguage.googleapis.com"
    ),
    mark!("simple/anthropic.svg", Some(0x191919), "anthropic.com"),
    mark!(
        "simple/huggingface.svg",
        Some(0xffb000),
        "huggingface.co",
        "hf.co"
    ),
    mark!("simple/perplexity.svg", Some(0x20808d), "perplexity.ai"),
    mark!("simple/ollama.svg", Some(0x111111), "ollama.com"),
    mark!(
        "simple/githubcopilot.svg",
        Some(0x111111),
        "githubcopilot.com"
    ),
    mark!(
        "simple/gitlab.svg",
        Some(0xfc6d26),
        "gitlab.com",
        "gitlab.io"
    ),
    mark!("simple/bitbucket.svg", Some(0x0052cc), "bitbucket.org"),
    mark!(
        "simple/stackoverflow.svg",
        Some(0xf58025),
        "stackoverflow.com",
        "stackexchange.com",
        "sstatic.net"
    ),
    mark!(
        "simple/docker.svg",
        Some(0x2496ed),
        "docker.com",
        "docker.io",
        "dockerhub.com"
    ),
    mark!("simple/npm.svg", Some(0xcb3837), "npmjs.com", "npmjs.org"),
    mark!("simple/yarn.svg", Some(0x2c8ebb), "yarnpkg.com"),
    mark!(
        "simple/jsdelivr.svg",
        Some(0xe84d3d),
        "jsdelivr.net",
        "jsdelivr.com"
    ),
    mark!("simple/nodedotjs.svg", Some(0x339933), "nodejs.org"),
    mark!(
        "simple/python.svg",
        Some(0x3776ab),
        "python.org",
        "pythonhosted.org"
    ),
    mark!("simple/pypi.svg", Some(0x3775a9), "pypi.org"),
    mark!(
        "simple/rust.svg",
        Some(0x111111),
        "rust-lang.org",
        "crates.io",
        "docs.rs"
    ),
    mark!("simple/go.svg", Some(0x00add8), "go.dev", "golang.org"),
    mark!(
        "simple/jetbrains.svg",
        Some(0x111111),
        "jetbrains.com",
        "jetbrains.net"
    ),
    mark!(
        "simple/vercel.svg",
        Some(0x111111),
        "vercel.com",
        "vercel.app"
    ),
    mark!(
        "simple/netlify.svg",
        Some(0x00ad9f),
        "netlify.app",
        "netlify.com"
    ),
    mark!(
        "simple/digitalocean.svg",
        Some(0x0080ff),
        "digitalocean.com"
    ),
    mark!("simple/nginx.svg", Some(0x009639), "nginx.org", "nginx.com"),
    mark!(
        "simple/ubuntu.svg",
        Some(0xe95420),
        "ubuntu.com",
        "canonical.com"
    ),
    mark!("simple/debian.svg", Some(0xa81d33), "debian.org"),
    mark!(
        "simple/linux.svg",
        Some(0x222222),
        "kernel.org",
        "linux.org"
    ),
    mark!(
        "simple/mozilla.svg",
        Some(0x111111),
        "mozilla.org",
        "mozilla.com",
        "mozilla.net"
    ),
    mark!("simple/firefox.svg", Some(0xff7139), "firefox.com"),
    mark!("simple/figma.svg", Some(0xf24e1e), "figma.com", "figma.net"),
    mark!("simple/canva.svg", Some(0x00c4cc), "canva.com"),
    mark!(
        "simple/adobe.svg",
        Some(0xff0000),
        "adobe.com",
        "adobe.io",
        "adobelogin.com"
    ),
    mark!(
        "simple/paypal.svg",
        Some(0x003087),
        "paypal.com",
        "paypalobjects.com"
    ),
    mark!("simple/stripe.svg", Some(0x635bff), "stripe.com"),
    mark!("simple/ebay.svg", Some(0xe53238), "ebay.com", "ebayimg.com"),
    mark!(
        "simple/shopify.svg",
        Some(0x7ab55c),
        "shopify.com",
        "shopifycdn.com"
    ),
    mark!(
        "simple/speedtest.svg",
        Some(0x141526),
        "speedtest.net",
        "ookla.com"
    ),
    mark!(
        "simple/fastly.svg",
        Some(0xff282d),
        "fastly.net",
        "fastly.com"
    ),
    mark!(
        "simple/akamai.svg",
        Some(0x0096d6),
        "akamai.com",
        "akamai.net",
        "akamaized.net"
    ),
    mark!("simple/duckduckgo.svg", Some(0xde5833), "duckduckgo.com"),
    mark!("simple/brave.svg", Some(0xfb542b), "brave.com"),
    mark!(
        "simple/wordpress.svg",
        Some(0x21759b),
        "wordpress.com",
        "wordpress.org"
    ),
    mark!("simple/medium.svg", Some(0x111111), "medium.com"),
    mark!("simple/quora.svg", Some(0xb92b27), "quora.com"),
    mark!(
        "simple/bluesky.svg",
        Some(0x1185fe),
        "bsky.app",
        "bsky.social"
    ),
    mark!("simple/mastodon.svg", Some(0x6364ff), "mastodon.social"),
    mark!("simple/pixiv.svg", Some(0x0096fa), "pixiv.net", "pximg.net"),
    mark!("simple/patreon.svg", Some(0x111111), "patreon.com"),
    mark!("lobe/muse.svg", None, "muse.ai"),
    mark!(
        "lobe/claude.svg",
        None,
        "claude.ai",
        "claude.com",
        "claudeusercontent.com"
    ),
    mark!("lobe/deepseek.svg", None, "deepseek.com"),
    mark!(
        "lobe/qwen.svg",
        None,
        "qwen.ai",
        "tongyi.aliyun.com",
        "qianwen.com"
    ),
    mark!("lobe/doubao.svg", None, "doubao.com"),
    mark!(
        "lobe/kimi.svg",
        None,
        "kimi.com",
        "kimi.moonshot.cn",
        "moonshot.cn",
        "moonshot.ai"
    ),
    mark!("lobe/grok.svg", None, "grok.x.com", "grok.com", "x.ai"),
    mark!("lobe/mistral.svg", None, "mistral.ai"),
    mark!("lobe/copilot.svg", None, "copilot.microsoft.com"),
    mark!(
        "lobe/cursor.svg",
        None,
        "cursor.com",
        "cursor.sh",
        "cursorapi.com"
    ),
    mark!(
        "lobe/zhipu.svg",
        None,
        "zhipuai.cn",
        "bigmodel.cn",
        "chatglm.cn"
    ),
    mark!("lobe/minimax.svg", None, "minimax.io", "minimax.chat"),
    mark!("lobe/openrouter.svg", None, "openrouter.ai"),
    mark!("lobe/cohere.svg", None, "cohere.com"),
    mark!("lobe/midjourney.svg", None, "midjourney.com"),
    mark!("lobe/suno.svg", None, "suno.com", "suno.ai"),
    mark!("web/jd.png", None, "jd.com", "360buyimg.com", "jd.hk"),
    mark!("web/dingtalk.png", None, "dingtalk.com", "dingding.xin"),
    mark!("web/youku.png", None, "youku.com", "ykimg.com"),
    mark!(
        "web/iqiyi.png",
        None,
        "iqiyi.com",
        "qiyi.com",
        "iqiyipic.com"
    ),
    mark!("web/csdn.png", None, "csdn.net", "csdnimg.cn"),
    mark!("web/gitee.png", None, "gitee.com"),
    mark!("web/bing.png", None, "bing.com", "bing.net"),
    mark!("web/linkedin.png", None, "linkedin.com", "licdn.com"),
    mark!(
        "web/vscode.png",
        None,
        "code.visualstudio.com",
        "vscode.dev",
        "vscode-cdn.net"
    ),
    mark!("web/xbox.png", None, "xbox.com", "xboxlive.com"),
    mark!("web/hulu.png", None, "hulu.com", "huluim.com"),
    mark!("web/yahoo.png", None, "yahoo.com", "yimg.com"),
    mark!("web/wps.png", None, "wps.cn", "wps.com", "kdocs.cn"),
    mark!(
        "web/pinduoduo.png",
        None,
        "pinduoduo.com",
        "yangkeduo.com",
        "pddpic.com"
    ),
    mark!("web/weiyun.png", None, "weiyun.com"),
    mark!("web/tencentmeeting.png", None, "meeting.tencent.com"),
    mark!("web/xunlei.png", None, "xunlei.com"),
    mark!("web/douyu.png", None, "douyu.com", "douyucdn.cn"),
    mark!("web/huya.png", None, "huya.com"),
    mark!("web/amap.png", None, "amap.com", "autonavi.com"),
    mark!("web/kugou.png", None, "kugou.com"),
    mark!("web/baidupan.png", None, "pan.baidu.com"),
    mark!("web/quark.png", None, "quark.cn"),
    mark!(
        "web/office.png",
        None,
        "office.com",
        "office.net",
        "microsoft365.com"
    ),
    mark!(
        "web/teams.png",
        None,
        "teams.microsoft.com",
        "teams.live.com"
    ),
];

fn identify(value: &str) -> Option<usize> {
    use std::{collections::HashMap, sync::OnceLock};
    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        SITES
            .iter()
            .enumerate()
            .flat_map(|(id, site)| site.hosts.iter().map(move |&domain| (domain, id)))
            .collect()
    });
    let host = value
        .split_once(':')
        .map_or(value, |(h, _)| h)
        .trim_end_matches('.');
    let lower;
    let mut suffix = if host.bytes().any(|b| b.is_ascii_uppercase()) {
        lower = host.to_ascii_lowercase();
        &lower[..]
    } else {
        host
    };
    // Try specific products before their parent brands.
    loop {
        if let Some(id) = index.get(suffix) {
            return Some(*id);
        }
        suffix = suffix.split_once('.')?.1;
    }
}

pub(super) fn process_brand(name: &str, path: &str) -> Option<&'static str> {
    let exe = if name.is_empty() { path } else { name }
        .rsplit(['/', '\\'])
        .next()?;
    for (host, aliases) in [
        (
            "work.weixin.qq.com",
            &["WXWorkWeb.exe", "WXWork.exe", "WXWorkLocal.exe"][..],
        ),
        (
            "wechat.com",
            &["WeChat.exe", "Weixin.exe", "WeChatAppEx.exe"],
        ),
        ("feishu.cn", &["Feishu.exe", "Lark.exe", "FeishuHelper.exe"]),
        ("x.com", &["Twitter.exe"]),
        (
            "workbuddy.cn",
            &["workbuddy.exe", "workbuddy", "workbuddy helper.exe"],
        ),
        (
            "codebuddy.cn",
            &[
                "codebuddy.exe",
                "codebuddy",
                "codebuddy cn.exe",
                "codebuddy helper.exe",
            ],
        ),
        (
            "qq.com",
            &[
                "qq.exe",
                "qqnt.exe",
                "qqprotect.exe",
                "qqexternal.exe",
                "qqapp.exe",
                "qqsclauncher.exe",
            ],
        ),
        (
            "y.qq.com",
            &["qqmusic.exe", "qqmusichelper.exe", "qqmusicexternal.exe"],
        ),
        (
            "openai.com",
            &[
                "codex.exe",
                "codex",
                "codex-cli.exe",
                "chatgpt.exe",
                "codexmanager.exe",
                "codex-app-server.exe",
            ],
        ),
        ("claude.ai", &["claude.exe", "claude", "claude-code.exe"]),
        ("cursor.com", &["cursor.exe", "cursorhelper.exe"]),
        (
            "vscode.dev",
            &["code.exe", "code - insiders.exe", "code-tunnel.exe"],
        ),
        ("chrome.google.com", &["chrome.exe", "chrome_proxy.exe"]),
        ("firefox.com", &["firefox.exe"]),
        ("github.com", &["githubdesktop.exe", "gh.exe"]),
        (
            "docker.com",
            &["docker.exe", "docker desktop.exe", "com.docker.backend.exe"],
        ),
        (
            "jetbrains.com",
            &[
                "idea64.exe",
                "goland64.exe",
                "pycharm64.exe",
                "webstorm64.exe",
                "rustrover64.exe",
                "clion64.exe",
                "rider64.exe",
            ],
        ),
        ("ollama.com", &["ollama.exe", "ollama app.exe"]),
        ("nodejs.org", &["node.exe"]),
        ("python.org", &["python.exe", "pythonw.exe"]),
        ("figma.com", &["figma.exe"]),
        ("notion.so", &["notion.exe"]),
        ("teams.microsoft.com", &["teams.exe", "ms-teams.exe"]),
        (
            "office.com",
            &[
                "winword.exe",
                "excel.exe",
                "powerpnt.exe",
                "outlook.exe",
                "onenote.exe",
            ],
        ),
        ("zoom.us", &["zoom.exe", "cpthost.exe"]),
        ("whatsapp.com", &["whatsapp.exe"]),
        ("signal.org", &["signal.exe"]),
        ("bilibili.com", &["bilibili.exe", "bilibili-livehime.exe"]),
        ("douyin.com", &["douyin.exe", "douyinlive.exe"]),
        (
            "pan.baidu.com",
            &["baidunetdisk.exe", "baidunetdiskhost.exe"],
        ),
        (
            "wps.cn",
            &[
                "wps.exe",
                "wpp.exe",
                "et.exe",
                "wpscloudsvr.exe",
                "wpspdf.exe",
            ],
        ),
        ("quark.cn", &["quark.exe", "quarkclouddrive.exe"]),
        ("xunlei.com", &["thunder.exe", "xunlei.exe"]),
        ("kugou.com", &["kugou.exe", "kugoumusic.exe"]),
        ("iqiyi.com", &["qiyiclient.exe", "iqiyi.exe"]),
        ("youku.com", &["youku.exe"]),
        (
            "epicgames.com",
            &["epicgameslauncher.exe", "epicwebhelper.exe"],
        ),
        ("brave.com", &["brave.exe"]),
        ("deepseek.com", &["deepseek.exe"]),
        (
            "steamcommunity.com",
            &["steam.exe", "steamwebhelper.exe", "steamservice.exe"],
        ),
        ("dingtalk.com", &["DingTalk.exe", "DingTalkApp.exe"]),
        ("meeting.tencent.com", &["wemeetapp.exe"]),
        ("discord.com", &["Discord.exe", "DiscordCanary.exe"]),
        ("telegram.org", &["Telegram.exe"]),
        ("slack.com", &["Slack.exe"]),
        ("spotify.com", &["Spotify.exe"]),
        ("music.163.com", &["cloudmusic.exe"]),
    ] {
        if aliases.iter().any(|alias| exe.eq_ignore_ascii_case(alias)) {
            return Some(host);
        }
    }
    None
}

// One 48px texture per mark per open panel. No DNS, favicon requests or disk cache.
#[derive(Default)]
pub(super) struct SiteIcons(Vec<std::cell::OnceCell<Option<ImageSrc>>>);

impl SiteIcons {
    pub fn preload() -> Self {
        let marks = Self(SITES.iter().map(|_| Default::default()).collect());
        for (_, host) in crate::ui::pages::SITES {
            let _ = marks.image(host);
        }
        marks
    }

    fn image(&self, host: &str) -> Option<ImageSrc> {
        let id = identify(host)?;
        self.0.get(id)?.get_or_init(|| raster(&SITES[id])).clone()
    }
}

thread_local! { static MARKS: SiteIcons = SiteIcons::preload(); }
pub(super) fn lookup(host: &str) -> Option<ImageSrc> {
    let host = if host == crate::routing::GITHUB {
        "github.com"
    } else {
        host
    };
    MARKS.with(|marks| marks.image(host))
}
fn raster(site: &Site) -> Option<ImageSrc> {
    const SIZE: u32 = 48;
    if site.data.starts_with(b"\x00\x00\x01\x00") || site.data.starts_with(b"\x89PNG") {
        let pixels = image::load_from_memory(site.data)
            .ok()?
            .resize_exact(SIZE, SIZE, image::imageops::FilterType::Triangle)
            .into_rgba8();

        return Some(ImageSrc::rgba(SIZE, SIZE, pixels.into_raw()));
    }
    let tree = usvg::Tree::from_data(site.data, &usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(SIZE, SIZE)?;
    let scale = SIZE as f32 / tree.size().width();
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    let mut pixels = image::RgbaImage::new(SIZE, SIZE);
    for (dst, src) in pixels.pixels_mut().zip(pixmap.pixels()) {
        let color = src.demultiply();
        let [r, g, b] = site
            .tint
            .map_or([color.red(), color.green(), color.blue()], |v| {
                [(v >> 16) as u8, (v >> 8) as u8, v as u8]
            });
        dst.0 = [r, g, b, color.alpha()];
    }
    Some(ImageSrc::rgba(SIZE, SIZE, pixels.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_marks_load_offline() {
        let marks = SiteIcons::preload();
        assert!(marks.0.iter().any(|cell| cell.get().is_none()));
        for (id, site) in SITES.iter().enumerate() {
            for &host in site.hosts {
                assert_eq!(identify(host), Some(id), "{host}");
                assert!(marks.image(host).is_some(), "{host}");
            }
        }
        assert_ne!(identify("aws.amazon.com"), identify("amazon.com"));
        assert_ne!(identify("music.youtube.com"), identify("youtube.com"));
        for host in ["muse.ai", "www.meta.com", "www.amazon.co.jp"] {
            assert!(marks.image(host).is_some(), "{host}");
        }
        for (_, host) in crate::ui::pages::SITES {
            assert!(marks.image(host).is_some(), "{host}");
        }
    }
    #[test]
    fn service_domains_and_helpers() {
        for (exe, host, sub) in [
            (
                "WorkBuddy.exe",
                "workbuddy.qq.com",
                "assets.workbuddy.cn:443",
            ),
            ("CodeBuddy.exe", "codebuddy.cn", "download.codebuddy.cn:443"),
        ] {
            assert!(lookup(host).is_some());
            assert_eq!(identify(host), identify(sub));
            assert_eq!(identify(host), identify(process_brand(exe, "").unwrap()));
            assert_ne!(identify(host), identify("qq.com"));
        }
        assert_ne!(identify("workbuddy.qq.com"), identify("codebuddy.cn"));
        for (host, brand) in [
            ("res.wx.qq.com:443", "wechat.com"),
            ("slardar-bd.feishu.cn:443", "feishu.cn"),
            ("cloud.tencent.com:443", "tencent.com"),
            ("pbs.twimg.com:443", "x.com"),
            ("api.X.COM.:443", "x.com"),
            ("work.weixin.qq.com", "wxwork.qq.com"),
        ] {
            assert!(identify(host).is_some());
            assert_eq!(identify(host), identify(brand));
        }
        assert_ne!(identify("qq.com"), identify("tencent.com"));
        assert_ne!(identify("y.qq.com"), identify("qq.com"));
        for exe in [
            "QQ.exe",
            "QQNT.exe",
            "QQMusic.exe",
            "Codex.exe",
            "Claude.exe",
            "Code.exe",
            "Chrome.exe",
            "wps.exe",
            "Steam.exe",
        ] {
            assert!(process_brand(exe, "").and_then(lookup).is_some(), "{exe}");
        }
        assert_eq!(
            process_brand("", r"C:\test\WXWorkWeb.exe"),
            Some("work.weixin.qq.com")
        );
        assert_eq!(process_brand("FEISHU.EXE", ""), Some("feishu.cn"));
        assert_eq!(process_brand("FakeWXWork.exe", ""), None);
        for host in ["notx.com", "x.com.example.org", "fakefeishu.cn"] {
            assert_eq!(identify(host), None);
        }
    }
    #[test]
    fn match_only_domain_boundaries() {
        let git = identify("github.com");
        assert!(git.is_some());
        assert_eq!(identify("Api.GitHub.COM.:443"), git);
        assert_eq!(identify("release-assets.githubusercontent.com:443"), git);
        for host in [
            "notgithub.com",
            "github.com.example.org",
            "[::1]:443",
            "127.0.0.1:443",
            "测试.org",
        ] {
            assert_eq!(identify(host), None);
        }
    }
}
