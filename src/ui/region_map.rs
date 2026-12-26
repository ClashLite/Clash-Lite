//! Lightweight dotted regional map rendered via pure SVG circles for the Home hero card.
use super::*;

pub(super) const MAP_W: f32 = 240.;
pub(super) const MAP_H: f32 = 108.;

struct RegionGeo {
    code: &'static str,
    lon: f32,
    lat: f32,
    zh: &'static str,
    en: &'static str,
}

const fn r(
    code: &'static str,
    lon: f32,
    lat: f32,
    zh: &'static str,
    en: &'static str,
) -> RegionGeo {
    RegionGeo {
        code,
        lon,
        lat,
        zh,
        en,
    }
}

/// Complete ISO 3166-1 alpha-2 country/territory coordinates (capital or major
/// network hub) so any global proxy node lights up at its real geographic position.
const REGIONS: &[RegionGeo] = &[
    // East & Southeast Asia
    r("HK", 114.17, 22.32, "中国香港", "Hong Kong"), // l10n: data
    r("MO", 113.54, 22.19, "中国澳门", "Macau"),     // l10n: data
    r("TW", 121.56, 25.03, "中国台湾", "Taiwan"),    // l10n: data
    r("CN", 116.40, 39.90, "中国", "China"),         // l10n: data
    r("JP", 139.69, 35.69, "日本", "Japan"),         // l10n: data
    r("KR", 126.98, 37.57, "韩国", "South Korea"),   // l10n: data
    r("KP", 125.76, 39.04, "朝鲜", "North Korea"),   // l10n: data
    r("MN", 106.91, 47.92, "蒙古", "Mongolia"),      // l10n: data
    r("SG", 103.82, 1.35, "新加坡", "Singapore"),    // l10n: data
    r("MY", 101.69, 3.139, "马来西亚", "Malaysia"),  // l10n: data
    r("TH", 100.50, 13.76, "泰国", "Thailand"),      // l10n: data
    r("VN", 106.66, 10.82, "越南", "Vietnam"),       // l10n: data
    r("PH", 120.98, 14.60, "菲律宾", "Philippines"), // l10n: data
    r("ID", 106.85, -6.21, "印度尼西亚", "Indonesia"), // l10n: data
    r("KH", 104.92, 11.56, "柬埔寨", "Cambodia"),    // l10n: data
    r("LA", 102.63, 17.97, "老挝", "Laos"),          // l10n: data
    r("MM", 96.17, 16.84, "缅甸", "Myanmar"),        // l10n: data
    r("BN", 114.94, 4.90, "文莱", "Brunei"),         // l10n: data
    r("TL", 125.57, -8.56, "东帝汶", "Timor-Leste"), // l10n: data
    // South & Central Asia
    r("IN", 72.88, 19.08, "印度", "India"), // l10n: data
    r("PK", 73.05, 33.68, "巴基斯坦", "Pakistan"), // l10n: data
    r("BD", 90.41, 23.81, "孟加拉国", "Bangladesh"), // l10n: data
    r("LK", 79.86, 6.93, "斯里兰卡", "Sri Lanka"), // l10n: data
    r("NP", 85.32, 27.72, "尼泊尔", "Nepal"), // l10n: data
    r("BT", 89.64, 27.47, "不丹", "Bhutan"), // l10n: data
    r("MV", 73.51, 4.18, "马尔代夫", "Maldives"), // l10n: data
    r("AF", 69.21, 34.56, "阿富汗", "Afghanistan"), // l10n: data
    r("KZ", 71.43, 51.17, "哈萨克斯坦", "Kazakhstan"), // l10n: data
    r("UZ", 69.24, 41.30, "乌兹别克斯坦", "Uzbekistan"), // l10n: data
    r("KG", 74.59, 42.87, "吉尔吉斯斯坦", "Kyrgyzstan"), // l10n: data
    r("TJ", 68.79, 38.56, "塔吉克斯坦", "Tajikistan"), // l10n: data
    r("TM", 58.38, 37.96, "土库曼斯坦", "Turkmenistan"), // l10n: data
    // Middle East & Caucasus
    r("AE", 55.27, 25.20, "阿联酋", "UAE"), // l10n: data
    r("SA", 46.72, 24.69, "沙特阿拉伯", "Saudi Arabia"), // l10n: data
    r("IL", 34.78, 32.09, "以色列", "Israel"), // l10n: data
    r("PS", 35.20, 31.90, "巴勒斯坦", "Palestine"), // l10n: data
    r("TR", 28.98, 41.01, "土耳其", "Turkey"), // l10n: data
    r("QA", 51.53, 25.29, "卡塔尔", "Qatar"), // l10n: data
    r("KW", 47.98, 29.38, "科威特", "Kuwait"), // l10n: data
    r("BH", 50.59, 26.23, "巴林", "Bahrain"), // l10n: data
    r("OM", 58.41, 23.59, "阿曼", "Oman"),  // l10n: data
    r("JO", 35.93, 31.95, "约旦", "Jordan"), // l10n: data
    r("LB", 35.50, 33.89, "黎巴嫩", "Lebanon"), // l10n: data
    r("IQ", 44.36, 33.32, "伊拉克", "Iraq"), // l10n: data
    r("IR", 51.39, 35.69, "伊朗", "Iran"),  // l10n: data
    r("SY", 36.29, 33.51, "叙利亚", "Syria"), // l10n: data
    r("YE", 44.21, 15.37, "也门", "Yemen"), // l10n: data
    r("GE", 44.79, 41.72, "格鲁吉亚", "Georgia"), // l10n: data
    r("AM", 44.51, 40.18, "亚美尼亚", "Armenia"), // l10n: data
    r("AZ", 49.87, 40.41, "阿塞拜疆", "Azerbaijan"), // l10n: data
    r("CY", 33.38, 35.19, "塞浦路斯", "Cyprus"), // l10n: data
    // Europe
    r("GB", -0.13, 51.51, "英国", "United Kingdom"), // l10n: data
    r("IE", -6.26, 53.35, "爱尔兰", "Ireland"),      // l10n: data
    r("FR", 2.35, 48.86, "法国", "France"),          // l10n: data
    r("DE", 8.68, 50.11, "德国", "Germany"),         // l10n: data
    r("NL", 4.90, 52.37, "荷兰", "Netherlands"),     // l10n: data
    r("BE", 4.35, 50.85, "比利时", "Belgium"),       // l10n: data
    r("LU", 6.13, 49.61, "卢森堡", "Luxembourg"),    // l10n: data
    r("CH", 8.54, 47.38, "瑞士", "Switzerland"),     // l10n: data
    r("AT", 16.37, 48.21, "奥地利", "Austria"),      // l10n: data
    r("IT", 12.50, 41.90, "意大利", "Italy"),        // l10n: data
    r("ES", -3.70, 40.42, "西班牙", "Spain"),        // l10n: data
    r("PT", -9.14, 38.72, "葡萄牙", "Portugal"),     // l10n: data
    r("AD", 1.52, 42.51, "安道尔", "Andorra"),       // l10n: data
    r("MC", 7.42, 43.74, "摩纳哥", "Monaco"),        // l10n: data
    r("LI", 9.52, 47.14, "列支敦士登", "Liechtenstein"), // l10n: data
    r("SM", 12.46, 43.94, "圣马力诺", "San Marino"), // l10n: data
    r("VA", 12.45, 41.90, "梵蒂冈", "Vatican City"), // l10n: data
    r("MT", 14.51, 35.90, "马耳他", "Malta"),        // l10n: data
    r("DK", 12.57, 55.68, "丹麦", "Denmark"),        // l10n: data
    r("NO", 10.75, 59.91, "挪威", "Norway"),         // l10n: data
    r("SE", 18.07, 59.33, "瑞典", "Sweden"),         // l10n: data
    r("FI", 24.94, 60.17, "芬兰", "Finland"),        // l10n: data
    r("IS", -21.94, 64.15, "冰岛", "Iceland"),       // l10n: data
    r("AX", 19.94, 60.10, "奥兰群岛", "Aland Islands"), // l10n: data
    r("FO", -6.77, 62.01, "法罗群岛", "Faroe Islands"), // l10n: data
    r("SJ", 15.63, 78.22, "斯瓦尔巴", "Svalbard"),   // l10n: data
    r("GG", -2.54, 49.46, "根西岛", "Guernsey"),     // l10n: data
    r("JE", -2.11, 49.18, "泽西岛", "Jersey"),       // l10n: data
    r("IM", -4.48, 54.15, "马恩岛", "Isle of Man"),  // l10n: data
    r("GI", -5.35, 36.14, "直布罗陀", "Gibraltar"),  // l10n: data
    r("PL", 21.01, 52.23, "波兰", "Poland"),         // l10n: data
    r("CZ", 14.44, 50.08, "捷克", "Czechia"),        // l10n: data
    r("SK", 17.11, 48.15, "斯洛伐克", "Slovakia"),   // l10n: data
    r("HU", 19.04, 47.50, "匈牙利", "Hungary"),      // l10n: data
    r("RO", 26.10, 44.43, "罗马尼亚", "Romania"),    // l10n: data
    r("BG", 23.32, 42.70, "保加利亚", "Bulgaria"),   // l10n: data
    r("GR", 23.73, 37.98, "希腊", "Greece"),         // l10n: data
    r("HR", 15.98, 45.82, "克罗地亚", "Croatia"),    // l10n: data
    r("SI", 14.51, 46.06, "斯洛文尼亚", "Slovenia"), // l10n: data
    r("RS", 20.46, 44.82, "塞尔维亚", "Serbia"),     // l10n: data
    r("BA", 18.41, 43.86, "波黑", "Bosnia & Herzegovina"), // l10n: data
    r("ME", 19.26, 42.44, "黑山", "Montenegro"),     // l10n: data
    r("MK", 21.43, 42.00, "北马其顿", "North Macedonia"), // l10n: data
    r("AL", 19.82, 41.33, "阿尔巴尼亚", "Albania"),  // l10n: data
    r("XK", 21.17, 42.66, "科索沃", "Kosovo"),       // l10n: data
    r("MD", 28.86, 47.01, "摩尔多瓦", "Moldova"),    // l10n: data
    r("UA", 30.52, 50.45, "乌克兰", "Ukraine"),      // l10n: data
    r("BY", 27.56, 53.90, "白俄罗斯", "Belarus"),    // l10n: data
    r("EE", 24.75, 59.44, "爱沙尼亚", "Estonia"),    // l10n: data
    r("LV", 24.11, 56.95, "拉脱维亚", "Latvia"),     // l10n: data
    r("LT", 25.28, 54.69, "立陶宛", "Lithuania"),    // l10n: data
    r("RU", 37.62, 55.76, "俄罗斯", "Russia"),       // l10n: data
    // North & Central America & Caribbean
    r("US", -118.24, 34.05, "美国", "United States"), // l10n: data
    r("CA", -79.38, 43.65, "加拿大", "Canada"),       // l10n: data
    r("MX", -99.13, 19.43, "墨西哥", "Mexico"),       // l10n: data
    r("GL", -51.72, 64.18, "格陵兰", "Greenland"),    // l10n: data
    r("PM", -56.17, 46.78, "圣皮埃尔", "Saint Pierre"), // l10n: data
    r("BM", -64.78, 32.29, "百慕大", "Bermuda"),      // l10n: data
    r("GT", -90.51, 14.63, "危地马拉", "Guatemala"),  // l10n: data
    r("BZ", -88.77, 17.25, "伯利兹", "Belize"),       // l10n: data
    r("HN", -87.21, 14.07, "洪都拉斯", "Honduras"),   // l10n: data
    r("SV", -89.22, 13.69, "萨尔瓦多", "El Salvador"), // l10n: data
    r("NI", -86.25, 12.14, "尼加拉瓜", "Nicaragua"),  // l10n: data
    r("CR", -84.09, 9.93, "哥斯达黎加", "Costa Rica"), // l10n: data
    r("PA", -79.52, 8.98, "巴拿马", "Panama"),        // l10n: data
    r("CU", -82.37, 23.11, "古巴", "Cuba"),           // l10n: data
    r("JM", -76.79, 18.00, "牙买加", "Jamaica"),      // l10n: data
    r("HT", -72.31, 18.59, "海地", "Haiti"),          // l10n: data
    r("DO", -69.93, 18.49, "多米尼加", "Dominican Republic"), // l10n: data
    r("PR", -66.11, 18.47, "波多黎各", "Puerto Rico"), // l10n: data
    r("BS", -77.36, 25.05, "巴哈马", "Bahamas"),      // l10n: data
    r("BB", -59.62, 13.10, "巴巴多斯", "Barbados"),   // l10n: data
    r("TT", -61.51, 10.66, "特立尼达和多巴哥", "Trinidad & Tobago"), // l10n: data
    r("KY", -81.38, 19.29, "开曼群岛", "Cayman Islands"), // l10n: data
    r("TC", -71.14, 21.47, "特克斯和凯科斯", "Turks & Caicos"), // l10n: data
    r("VI", -64.93, 18.34, "美属维尔京", "U.S. Virgin Islands"), // l10n: data
    r("VG", -64.62, 18.43, "英属维尔京", "British Virgin Islands"), // l10n: data
    r("AG", -61.85, 17.12, "安提瓜和巴布达", "Antigua & Barbuda"), // l10n: data
    r("KN", -62.72, 17.30, "圣基茨和尼维斯", "Saint Kitts & Nevis"), // l10n: data
    r("DM", -61.39, 15.30, "多米尼克", "Dominica"),   // l10n: data
    r("LC", -61.00, 14.01, "圣卢西亚", "Saint Lucia"), // l10n: data
    r("VC", -61.22, 13.16, "圣文森特", "Saint Vincent"), // l10n: data
    r("GD", -61.75, 12.05, "格林纳达", "Grenada"),    // l10n: data
    r("AW", -70.03, 12.52, "阿鲁巴", "Aruba"),        // l10n: data
    r("CW", -68.93, 12.11, "库拉索", "Curaçao"),      // l10n: data
    r("BQ", -68.27, 12.15, "博奈尔", "Caribbean Netherlands"), // l10n: data
    r("SX", -63.05, 18.02, "荷属圣马丁", "Sint Maarten"), // l10n: data
    r("MF", -63.08, 18.07, "法属圣马丁", "Saint Martin"), // l10n: data
    r("BL", -62.85, 17.90, "圣巴泰勒米", "Saint Barthélemy"), // l10n: data
    r("GP", -61.55, 16.24, "瓜德罗普", "Guadeloupe"), // l10n: data
    r("MQ", -61.07, 14.62, "马提尼克", "Martinique"), // l10n: data
    r("MS", -62.21, 16.71, "蒙特塞拉特", "Montserrat"), // l10n: data
    r("AI", -63.06, 18.22, "安圭拉", "Anguilla"),     // l10n: data
    // South America
    r("BR", -46.63, -23.55, "巴西", "Brazil"), // l10n: data
    r("AR", -58.38, -34.60, "阿根廷", "Argentina"), // l10n: data
    r("CL", -70.65, -33.45, "智利", "Chile"),  // l10n: data
    r("CO", -74.07, 4.71, "哥伦比亚", "Colombia"), // l10n: data
    r("PE", -77.04, -12.05, "秘鲁", "Peru"),   // l10n: data
    r("VE", -66.90, 10.48, "委内瑞拉", "Venezuela"), // l10n: data
    r("EC", -78.47, -0.18, "厄瓜多尔", "Ecuador"), // l10n: data
    r("BO", -68.12, -16.49, "玻利维亚", "Bolivia"), // l10n: data
    r("PY", -57.58, -25.26, "巴拉圭", "Paraguay"), // l10n: data
    r("UY", -56.16, -34.90, "乌拉圭", "Uruguay"), // l10n: data
    r("GY", -58.16, 6.80, "圭亚那", "Guyana"), // l10n: data
    r("SR", -55.20, 5.85, "苏里南", "Suriname"), // l10n: data
    r("GF", -52.33, 4.92, "法属圭亚那", "French Guiana"), // l10n: data
    r("FK", -57.85, -51.70, "福克兰群岛", "Falkland Islands"), // l10n: data
    // Africa
    r("ZA", 28.05, -26.20, "南非", "South Africa"), // l10n: data
    r("EG", 31.24, 30.04, "埃及", "Egypt"),         // l10n: data
    r("NG", 3.38, 6.52, "尼日利亚", "Nigeria"),     // l10n: data
    r("KE", 36.82, -1.29, "肯尼亚", "Kenya"),       // l10n: data
    r("MA", -6.85, 34.02, "摩洛哥", "Morocco"),     // l10n: data
    r("DZ", 3.06, 36.75, "阿尔及利亚", "Algeria"),  // l10n: data
    r("TN", 10.18, 36.81, "突尼斯", "Tunisia"),     // l10n: data
    r("LY", 13.19, 32.89, "利比亚", "Libya"),       // l10n: data
    r("EH", -13.20, 27.15, "西撒哈拉", "Western Sahara"), // l10n: data
    r("ET", 38.75, 9.03, "埃塞俄比亚", "Ethiopia"), // l10n: data
    r("GH", -0.19, 5.60, "加纳", "Ghana"),          // l10n: data
    r("CI", -4.03, 5.36, "科特迪瓦", "Côte d'Ivoire"), // l10n: data
    r("SN", -17.44, 14.72, "塞内加尔", "Senegal"),  // l10n: data
    r("TZ", 39.21, -6.79, "坦桑尼亚", "Tanzania"),  // l10n: data
    r("UG", 32.58, 0.35, "乌干达", "Uganda"),       // l10n: data
    r("RW", 30.06, -1.94, "卢旺达", "Rwanda"),      // l10n: data
    r("BI", 29.36, -3.38, "布隆迪", "Burundi"),     // l10n: data
    r("AO", 13.23, -8.84, "安哥拉", "Angola"),      // l10n: data
    r("MZ", 32.59, -25.97, "莫桑比克", "Mozambique"), // l10n: data
    r("ZW", 31.05, -17.83, "津巴布韦", "Zimbabwe"), // l10n: data
    r("ZM", 28.28, -15.39, "赞比亚", "Zambia"),     // l10n: data
    r("BW", 25.92, -24.63, "博茨瓦纳", "Botswana"), // l10n: data
    r("NA", 17.08, -22.56, "纳米比亚", "Namibia"),  // l10n: data
    r("LS", 27.48, -29.32, "莱索托", "Lesotho"),    // l10n: data
    r("SZ", 31.13, -26.31, "斯威士兰", "Eswatini"), // l10n: data
    r("MW", 33.79, -13.96, "马拉维", "Malawi"),     // l10n: data
    r("MG", 47.51, -18.88, "马达加斯加", "Madagascar"), // l10n: data
    r("MU", 57.50, -20.16, "毛里求斯", "Mauritius"), // l10n: data
    r("RE", 55.45, -20.88, "留尼汪", "Réunion"),    // l10n: data
    r("YT", 45.23, -12.78, "马约特", "Mayotte"),    // l10n: data
    r("SC", 55.45, -4.62, "塞舌尔", "Seychelles"),  // l10n: data
    r("KM", 43.26, -11.70, "科摩罗", "Comoros"),    // l10n: data
    r("DJ", 43.15, 11.59, "吉布提", "Djibouti"),    // l10n: data
    r("ER", 38.93, 15.33, "厄立特里亚", "Eritrea"), // l10n: data
    r("SO", 45.32, 2.05, "索马里", "Somalia"),      // l10n: data
    r("SD", 32.56, 15.50, "苏丹", "Sudan"),         // l10n: data
    r("SS", 31.58, 4.86, "南苏丹", "South Sudan"),  // l10n: data
    r("TD", 15.05, 12.13, "乍得", "Chad"),          // l10n: data
    r("CM", 11.50, 3.85, "喀麦隆", "Cameroon"),     // l10n: data
    r("CF", 18.56, 4.39, "中非", "Central African Republic"), // l10n: data
    r("CD", 15.27, -4.44, "刚果（金）", "DR Congo"), // l10n: data
    r("CG", 15.28, -4.27, "刚果（布）", "Congo"),   // l10n: data
    r("GA", 9.47, 0.42, "加蓬", "Gabon"),           // l10n: data
    r("GQ", 8.78, 3.75, "赤道几内亚", "Equatorial Guinea"), // l10n: data
    r("ST", 6.73, 0.34, "圣多美和普林西比", "São Tomé & Príncipe"), // l10n: data
    r("BJ", 2.43, 6.37, "贝宁", "Benin"),           // l10n: data
    r("TG", 1.21, 6.17, "多哥", "Togo"),            // l10n: data
    r("BF", -1.52, 12.37, "布基纳法索", "Burkina Faso"), // l10n: data
    r("ML", -8.00, 12.64, "马里", "Mali"),          // l10n: data
    r("NE", 2.13, 13.51, "尼日尔", "Niger"),        // l10n: data
    r("MR", -15.96, 18.09, "毛里塔尼亚", "Mauritania"), // l10n: data
    r("GM", -16.58, 13.45, "冈比亚", "Gambia"),     // l10n: data
    r("GW", -15.62, 11.86, "几内亚比绍", "Guinea-Bissau"), // l10n: data
    r("GN", -13.68, 9.51, "几内亚", "Guinea"),      // l10n: data
    r("SL", -13.23, 8.48, "塞拉利昂", "Sierra Leone"), // l10n: data
    r("LR", -10.80, 6.30, "利比里亚", "Liberia"),   // l10n: data
    r("CV", -23.51, 14.92, "佛得角", "Cabo Verde"), // l10n: data
    r("SH", -5.70, -15.97, "圣赫勒拿", "Saint Helena"), // l10n: data
    // Oceania
    r("AU", 151.21, -33.87, "澳大利亚", "Australia"), // l10n: data
    r("NZ", 174.76, -36.85, "新西兰", "New Zealand"), // l10n: data
    r("PG", 147.18, -9.44, "巴布亚新几内亚", "Papua New Guinea"), // l10n: data
    r("FJ", 178.44, -18.14, "斐济", "Fiji"),          // l10n: data
    r("SB", 159.95, -9.43, "所罗门群岛", "Solomon Islands"), // l10n: data
    r("VU", 168.32, -17.73, "瓦努阿图", "Vanuatu"),   // l10n: data
    r("NC", 166.46, -22.28, "新喀里多尼亚", "New Caledonia"), // l10n: data
    r("WS", -171.77, -13.83, "萨摩亚", "Samoa"),      // l10n: data
    r("AS", -170.70, -14.28, "美属萨摩亚", "American Samoa"), // l10n: data
    r("TO", -175.20, -21.14, "汤加", "Tonga"),        // l10n: data
    r("PF", -149.56, -17.54, "法属波利尼西亚", "French Polynesia"), // l10n: data
    r("CK", -159.78, -21.21, "库克群岛", "Cook Islands"), // l10n: data
    r("NU", -169.92, -19.05, "纽埃", "Niue"),         // l10n: data
    r("GU", 144.79, 13.44, "关岛", "Guam"),           // l10n: data
    r("MP", 145.75, 15.18, "北马里亚纳", "Northern Mariana"), // l10n: data
    r("PW", 134.48, 7.50, "帕劳", "Palau"),           // l10n: data
    r("FM", 158.16, 6.92, "密克罗尼西亚", "Micronesia"), // l10n: data
    r("MH", 171.18, 7.09, "马绍尔群岛", "Marshall Islands"), // l10n: data
    r("KI", 172.98, 1.45, "基里巴斯", "Kiribati"),    // l10n: data
    r("NR", 166.93, -0.52, "瑙鲁", "Nauru"),          // l10n: data
    r("TV", 179.19, -8.52, "图瓦卢", "Tuvalu"),       // l10n: data
    r("WF", -176.17, -13.28, "瓦利斯和富图纳", "Wallis & Futuna"), // l10n: data
    r("TK", -171.85, -9.20, "托克劳", "Tokelau"),     // l10n: data
    r("NF", 167.95, -29.04, "诺福克岛", "Norfolk Island"), // l10n: data
    r("CX", 105.63, -10.42, "圣诞岛", "Christmas Island"), // l10n: data
    r("CC", 96.83, -12.19, "科科斯群岛", "Cocos Islands"), // l10n: data
    r("PN", -130.10, -25.07, "皮特凯恩群岛", "Pitcairn Islands"), // l10n: data
    r("IO", 72.42, -7.31, "英属印度洋领地", "British Indian Ocean"), // l10n: data
    // Antarctica
    r("AQ", 0.0, -75.0, "南极洲", "Antarctica"), // l10n: data
];

// 96x48 equirectangular world land mask (lon -180..180, lat 80..-60).
// '#' marks land cells; sampled smoothly into a dotted regional crop.
const WORLD_W: usize = 96;
const WORLD_H: usize = 48;
const WORLD_LAT_MAX: f32 = 80.;
const WORLD_LAT_MIN: f32 = -60.;

const WORLD_MASK: [&str; WORLD_H] = [
    "................................................................................................",
    "..................................########......................................................",
    "....................####........###########.....................................................",
    "...............###########.....###########.........######.......########################........",
    "............###############....##########.......###########..###############################....",
    "..........##################....########......################################################..",
    ".........####################....######......#################################################..",
    "........######################....####......##################################################..",
    ".........#####################.............##################################################...",
    "...........###################............##################################################....",
    "...........###################...........###################################################....",
    "............#################...........###################################################.....",
    "............################...........###################################################......",
    ".............##############............##################################################.......",
    ".............#############............######.###########################################........",
    "..............###########.............#####..##########################################.........",
    "...............##########.............####...#########################################..##......",
    "...............#########.............#####...########################################...##......",
    "................########..............####..########################################...##.......",
    ".................#######..............#############################################...##........",
    "..................######.............#############################################...#..........",
    "...................#####............#############################################...............",
    "....................####...........#############################################................",
    ".....................###..........############################################..................",
    "......................##.........###########################################....................",
    ".......................#.........#########################################......................",
    "........................##.......#######################################..#.....................",
    ".........................####....########################.######..#####...##....................",
    "..........................######.######################...#####....###....##....................",
    "..........................############################....####.....##.....#.....................",
    "...........................##########################.....###......#............................",
    "...........................#########################.......#.......##....##.....................",
    "............................#######################................##...###.....................",
    "............................######################..................##.###...##.................",
    ".............................#####################.....................##...####................",
    "..............................###################...........................#####...............",
    "...............................#################...........................#######..............",
    "................................###############...........................########..............",
    ".................................#############............................#########.............",
    "..................................###########.............................#########.............",
    "...................................#########...............................#######..............",
    "....................................#######.................................#####.....#.........",
    ".....................................#####...........................................##.........",
    "......................................###...........................................##..........",
    ".......................................##.......................................................",
    "................................................................................................",
    "................................................................................................",
    "................................................................................................",
];

fn lookup(code: &str) -> Option<&'static RegionGeo> {
    REGIONS.iter().find(|r| r.code.eq_ignore_ascii_case(code))
}

fn is_land(lon: f32, lat: f32) -> bool {
    if !(WORLD_LAT_MIN..=WORLD_LAT_MAX).contains(&lat) {
        return false;
    }
    let wrapped = ((lon + 180.).rem_euclid(360.)) / 360.;
    let col = ((wrapped * WORLD_W as f32).floor() as usize).min(WORLD_W - 1);
    let row_f = (WORLD_LAT_MAX - lat) / (WORLD_LAT_MAX - WORLD_LAT_MIN) * WORLD_H as f32;
    let row = (row_f.floor().max(0.) as usize).min(WORLD_H - 1);
    WORLD_MASK[row].as_bytes().get(col) == Some(&b'#')
}

type MapCacheKey = (String, u32, u32);
type MapCacheVal = (nsh_core::canvas::Drawing, f32, f32);

thread_local! {
    static MAP_CACHE: std::cell::RefCell<Vec<(MapCacheKey, MapCacheVal)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(in crate::ui) fn clear_cache() {
    MAP_CACHE.with_borrow_mut(|c| {
        c.clear();
        c.shrink_to_fit();
    });
}

fn cached_drawing(
    code: &str,
    accent_rgb: u32,
    ring_rgb: u32,
) -> Option<(MapCacheVal, &'static RegionGeo)> {
    use nsh_core::canvas::{CanvasOp, FillRule, Num, Paint, PathOp};
    use std::sync::Arc;
    let geo = lookup(code)?;
    let key = (geo.code.to_owned(), accent_rgb, ring_rgb);
    let hit = MAP_CACHE.with_borrow(|cache| {
        cache
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.clone())
    });
    if let Some(val) = hit {
        return Some((val, geo));
    }
    let span_lon = 86.0_f32;
    let span_lat = 42.0_f32;
    let lon_min = geo.lon - span_lon * 0.48;
    let lat_max = (geo.lat + span_lat * 0.60).clamp(WORLD_LAT_MIN + span_lat, WORLD_LAT_MAX);

    let mut drawing = view_box_drawing(MAP_W, MAP_H, false);
    let step = 5.5_f32;
    let cols = (MAP_W / step).floor() as usize;
    let rows = (MAP_H / step).floor() as usize;

    for r in 0..rows {
        let y = (r as f32 + 0.5) * step;
        let v = y / MAP_H;
        let fade_y = (v / 0.14).min(1.).min(((1. - v) / 0.14).min(1.));
        let lat = lat_max - v * span_lat;

        for c in 0..cols {
            let x = (c as f32 + 0.5) * step;
            let u = x / MAP_W;
            let fade_x = ((u - 0.04) / 0.34).clamp(0., 1.) * (((1. - u) / 0.08).clamp(0., 1.));
            if fade_x <= 0.04 {
                continue;
            }
            let lon = lon_min + u * span_lon;
            if !is_land(lon, lat) {
                continue;
            }
            let alpha = (0.44 * fade_x * fade_y).clamp(0.04, 0.46);
            drawing
                .ops
                .push(CanvasOp::FillStyle(Paint::Color(color_rgba(
                    accent_rgb, alpha,
                ))));
            let dot: Arc<[PathOp]> = Arc::from([PathOp::Arc {
                x: Num::Const(x),
                y: Num::Const(y),
                radius: Num::Const(1.4),
                start: Num::Const(0.),
                end: Num::Const(std::f32::consts::TAU),
                ccw: false,
            }]);
            drawing
                .ops
                .push(CanvasOp::Fill(Some(dot), FillRule::NonZero));
        }
    }

    let pin_x = ((geo.lon - lon_min) / span_lon * MAP_W).clamp(24., MAP_W - 72.);
    let pin_y = ((lat_max - geo.lat) / span_lat * MAP_H).clamp(18., MAP_H - 18.);

    for (radius, color, alpha) in [
        (17.0_f32, accent_rgb, 0.11_f32),
        (9.5, accent_rgb, 0.22),
        (5.2, ring_rgb, 1.0),
        (3.6, accent_rgb, 1.0),
    ] {
        drawing
            .ops
            .push(CanvasOp::FillStyle(Paint::Color(color_rgba(color, alpha))));
        let circle: Arc<[PathOp]> = Arc::from([PathOp::Arc {
            x: Num::Const(pin_x),
            y: Num::Const(pin_y),
            radius: Num::Const(radius),
            start: Num::Const(0.),
            end: Num::Const(std::f32::consts::TAU),
            ccw: false,
        }]);
        drawing
            .ops
            .push(CanvasOp::Fill(Some(circle), FillRule::NonZero));
    }

    let val = (drawing, pin_x, pin_y);
    MAP_CACHE.with_borrow_mut(|cache| {
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push((key, val.clone()));
    });
    Some((val, geo))
}

pub(super) fn region_map_view(code: &str) -> Option<AnyElement> {
    let zh = clashlite::i18n::current_tag() == "zh-CN";
    let accent_rgb = accent_hex();
    let ring_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
    let ((drawing, pin_x, pin_y), geo) = cached_drawing(code, accent_rgb, ring_rgb)?;
    let label = if zh { geo.zh } else { geo.en }.to_owned();

    Some(
        view()
            .test_id("home-exit-map")
            .w(px(MAP_W))
            .h(px(MAP_H))
            .overflow_hidden()
            .child(canvas(drawing).w(px(MAP_W)).h(px(MAP_H)))
            .child(
                view()
                    .absolute()
                    .left(px(pin_x + 12.))
                    .top(px((pin_y - 9.).max(4.)))
                    .child(
                        text(label)
                            .number_of_lines(1)
                            .text_size(px(TEXT_SMALL))
                            .font_weight(crate::ui::components::weight_semibold())
                            .text_color(accent()),
                    ),
            )
            .into_element(),
    )
}

/// Full-world dot-matrix backdrop reusing `WORLD_MASK`, plus the dashed flight
/// trail for the Proxy Groups empty state.
pub(super) fn world_empty_map_svg(is_dark: bool) -> String {
    world_svg(is_dark, true)
}

pub(super) fn world_view() -> AnyElement {
    // Avoid rebuilding thousands of SVG dots on each dashboard refresh.
    thread_local! {
        static WORLD: [std::cell::OnceCell<nsh_core::canvas::Drawing>; 2] = Default::default();
    }
    let night = dark();
    let drawing = WORLD.with(|cache| {
        cache[night as usize]
            .get_or_init(|| nsh_core::svg::drawing(&world_svg(night, false)).unwrap_or_default())
            .clone()
    });
    view()
        .test_id("home-world-map")
        .w(px(168.))
        .flex_shrink(1.)
        .min_w(px(0.))
        .h(px(84.))
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(canvas(drawing).w_full().h(px(84.)))
        .into_element()
}

fn world_svg(is_dark: bool, trail_visible: bool) -> String {
    let (dots, trail, surface) = if is_dark {
        ("#424d5e", "#739ac6", "#16171a")
    } else {
        ("#c7d2df", "#7d9fc8", "#f7f8fa")
    };
    let mut svg = String::with_capacity(24 * 1024);
    svg.push_str(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 384 192" fill="none">"##);
    for (row, line) in WORLD_MASK.iter().enumerate() {
        let y = row * 4 + 2;
        for (col, byte) in line.bytes().enumerate() {
            if byte == b'#' {
                let x = col * 4 + 2;
                svg.push_str(&format!(
                    r##"<circle cx="{x}" cy="{y}" r="1.15" fill="{dots}"/>"##
                ));
            }
        }
    }
    if !trail_visible {
        svg.push_str("</svg>");
        return svg;
    }
    svg.push_str(&format!(
        r##"<path d="M74 104C105 78 169 74 172 106C175 137 122 129 145 97S222 64 237 70" fill="none" stroke="{trail}" stroke-dasharray="3 5" stroke-width="1.55" stroke-linecap="round"/>"##
    ));
    svg.push_str(&format!(
        r##"<circle cx="74" cy="104" r="4" fill="{trail}" stroke="{surface}" stroke-width="2"/>"##
    ));
    svg.push_str("</svg>");
    svg
}

/// Blue paper-plane overlay in the same `384x192` coordinate space as
/// `world_empty_map_svg`, separated so hover can nudge the plane smoothly.
pub(super) fn world_empty_plane_svg(is_dark: bool) -> String {
    let (plane, fold, light, surface) = if is_dark {
        ("#499fff", "#2371c6", "#c6e2ff", "#16171a")
    } else {
        ("#2286f3", "#084aa9", "#89c3ff", "#f7f8fa")
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 384 192" fill="none">
<g stroke-linejoin="round">
<path fill="{plane}" stroke="{surface}" stroke-width="5" d="M224 61L277 43 256 94 245 78 235 85 236 71Z"/>
<path fill="{plane}" d="M224 61L277 43 256 94 240 74Z"/>
<path fill="{light}" d="M224 61L277 43 237 71Z"/>
<path fill="{fold}" d="M237 71L277 43 244 76 235 85Z"/>
<path fill="{plane}" d="M235 85l9-9 3 4Z"/>
</g>
</svg>"##
    )
}

/// Compact label-free dotted map used as a subtle corner backdrop on the IP card.
pub(super) fn region_map_backdrop(code: &str, width: f32, height: f32) -> Option<AnyElement> {
    let accent_rgb = accent_hex();
    let ring_rgb = if dark() { 0x1d1f23 } else { 0xffffff };
    let ((drawing, _, _), _) = cached_drawing(code, accent_rgb, ring_rgb)?;
    Some(
        view()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(canvas(drawing).w(px(width)).h(px(height)))
            .into_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvas_draws_beacons_and_bounds_region_cache() {
        assert!(
            REGIONS.len() >= 240,
            "expected worldwide coverage, got {}",
            REGIONS.len()
        );
        for geo in REGIONS {
            use nsh_core::canvas::{CanvasOp, Num, PathOp};
            let ((drawing, x, y), _) = cached_drawing(geo.code, 0x146cd6, 0xffffff).unwrap();
            assert!((0.0..=MAP_W).contains(&x) && (0.0..=MAP_H).contains(&y));
            let Some(CanvasOp::Fill(Some(path), _)) = drawing.ops.last() else {
                panic!("missing pin for {}", geo.code)
            };
            assert!(
                matches!(path.first(),Some(PathOp::Arc{x:Num::Const(px),y:Num::Const(py),radius:Num::Const(r),..}) if *px==x && *py==y && *r>0.)
            );
        }
        assert_eq!(MAP_CACHE.with_borrow(Vec::len), 8);
        clear_cache();
        assert!(MAP_CACHE.with_borrow(Vec::is_empty));
        for ring in [0xffffff, 0xffffff, 0x1d1f23] {
            cached_drawing("JP", 0x146cd6, ring).unwrap();
        }
        assert_eq!(MAP_CACHE.with_borrow(Vec::len), 2);
        clear_cache();
    }

    #[test]
    fn world_empty_map_and_plane_render_in_light_and_dark() {
        for is_dark in [false, true] {
            for (name, markup) in [
                ("map", world_empty_map_svg(is_dark)),
                ("plane", world_empty_plane_svg(is_dark)),
            ] {
                let drawing = nsh_core::svg::drawing(&markup).expect("valid SVG");
                assert!(!drawing.ops.is_empty(), "{name} produced no ops");
                let pixels = nsh_core::svg::rasterize(markup.as_bytes(), 128).unwrap();
                assert!(
                    pixels.pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
                    "{name} rasterized empty"
                );
            }
        }
    }
}
