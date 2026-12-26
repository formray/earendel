export type LightChatTrial = {
  name: string
  size: string
  quant: 'Q4_K_M' | 'Q8_0'
  sha256: string
  matches: number
  medianMs: number
  templateErrors: number
  commonCount: number
  perMinute: number
  allMedianMs: number
  rssGB: number
  scores: number[]
}

// 25 December 2026. Chat delivery on one Mac, not an engine ranking or a download order.

// 25 December 2026. Chat delivery on one Mac, not an engine ranking or a download order.
export const lightChat30: LightChatTrial[] = [
  {"name": "Nemotron 3.5 Bolt E4B", "size": "E4B", "quant": "Q4_K_M", "sha256": "813360d24b7a366bd376f6ad479d4064d33c00568a9ca69eee514832f31f6514", "matches": 23, "medianMs": 0, "commonCount": 0, "perMinute": 19.43, "allMedianMs": 1108.0, "rssGB": 7.040008192, "scores": [4, 3, 4, 5, 4, 3], "templateErrors": 0},
  {"name": "Nemotron 3 Nano 4B", "size": "4B", "quant": "Q4_K_M", "sha256": "be5d9a656a51922f24f1f09a759cebb694e1f5d9728bf0ef9f8c972c5a0b5ef2", "matches": 21, "medianMs": 0, "commonCount": 0, "perMinute": 28.08, "allMedianMs": 713.5, "rssGB": 4.160749568, "scores": [4, 3, 2, 3, 5, 4], "templateErrors": 0},
  {"name": "LFM2.5 2.6B", "size": "2.6B", "quant": "Q4_K_M", "sha256": "02a8b7e17487d326e46d68ce0ba24211e1b80a14c4cd0597fa73c1cd697f52ed", "matches": 19, "medianMs": 0, "commonCount": 0, "perMinute": 10.16, "allMedianMs": 3759.0, "rssGB": 2.316435456, "scores": [1, 5, 2, 4, 3, 4], "templateErrors": 0},
  {"name": "Gemma 4 E4B", "size": "E4B", "quant": "Q4_K_M", "sha256": "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87", "matches": 18, "medianMs": 0, "commonCount": 0, "perMinute": 25.26, "allMedianMs": 1147.5, "rssGB": 5.824610304, "scores": [2, 2, 2, 5, 3, 4], "templateErrors": 0},
  {"name": "Granite 4.2 8B", "size": "8B", "quant": "Q4_K_M", "sha256": "16a9369d0805f80b7377d25d87f937a90c05dc04ad79173a52001e42c9aab311", "matches": 18, "medianMs": 0, "commonCount": 0, "perMinute": 16.86, "allMedianMs": 649.5, "rssGB": 8.540913664, "scores": [4, 2, 2, 3, 4, 3], "templateErrors": 0},
  {"name": "Ministral 3 8B", "size": "8B", "quant": "Q4_K_M", "sha256": "33e7a72cf5e6e2cfc2f2847075acc013d68bba023e35310cef86b5cf8fdca761", "matches": 17, "medianMs": 0, "commonCount": 0, "perMinute": 20.19, "allMedianMs": 776.0, "rssGB": 7.99776768, "scores": [4, 3, 2, 5, 0, 3], "templateErrors": 0},
  {"name": "K2 Horizon 3.7B", "size": "3.7B", "quant": "Q4_K_M", "sha256": "07773aed93890d4f5d08b421430000d5c8d73cefc74fbdc32e67d820f23207b2", "matches": 10, "medianMs": 0, "commonCount": 0, "perMinute": 14.56, "allMedianMs": 1157.0, "rssGB": 6.123159552, "scores": [3, 0, 1, 0, 2, 4], "templateErrors": 0},
  {"name": "LFM3 VL 2B", "size": "2B", "quant": "Q4_K_M", "sha256": "56dac2e192ff0d9ab8507f4f1aeb4aed0463449bbbefaac79497f041c95f21eb", "matches": 9, "medianMs": 0, "commonCount": 0, "perMinute": 18.8, "allMedianMs": 609.5, "rssGB": 1.690648576, "scores": [1, 0, 2, 2, 3, 1], "templateErrors": 0},
  {"name": "Granite 4.2 3B", "size": "3B", "quant": "Q4_K_M", "sha256": "e0406663965846ae22a403456eb826ccce5f450840491f71952f18a7cb78e7d5", "matches": 9, "medianMs": 0, "commonCount": 0, "perMinute": 10.89, "allMedianMs": 602.0, "rssGB": 3.99302656, "scores": [1, 0, 2, 1, 1, 4], "templateErrors": 0},
  {"name": "Ministral 3 3B", "size": "3B", "quant": "Q4_K_M", "sha256": "9ed150d4367e68df0ac8e1540f6ddc65b42d0ee26378329d1ecbca60f93fc5f8", "matches": 7, "medianMs": 0, "commonCount": 0, "perMinute": 12.31, "allMedianMs": 647.0, "rssGB": 4.365451264, "scores": [2, 1, 2, 2, 0, 0], "templateErrors": 5},
  {"name": "LFM3 1.7B", "size": "1.7B", "quant": "Q4_K_M", "sha256": "3793e1e6e2266919d6e015287221b41100175a98eddaba92e111aed3b05c93c4", "matches": 2, "medianMs": 0, "commonCount": 0, "perMinute": 2.57, "allMedianMs": 1225.0, "rssGB": 1.709473792, "scores": [0, 0, 1, 0, 0, 1], "templateErrors": 0},
  {"name": "Nanbeige 4.3 3B", "size": "3B", "quant": "Q4_K_M", "sha256": "13e6af49c47760a4f05cb438ca6d0828ff351f937e9f3fd78ae87a54b23c67d8", "matches": 1, "medianMs": 0, "commonCount": 0, "perMinute": 0.32, "allMedianMs": 3347.5, "rssGB": 6.263701504, "scores": [0, 0, 0, 0, 0, 1], "templateErrors": 0},
  {"name": "Nemotron 3.5 Bolt E4B", "size": "E4B", "quant": "Q8_0", "sha256": "0c0a29a1660ce33bb26e41c7967448682776121c6ab149bfc64398a6cb7a972e", "matches": 25, "medianMs": 0, "commonCount": 0, "perMinute": 17.1, "allMedianMs": 1121.5, "rssGB": 8.858353664, "scores": [4, 3, 4, 5, 5, 4], "templateErrors": 0},
  {"name": "LFM2.5 2.6B", "size": "2.6B", "quant": "Q8_0", "sha256": "1e22128dfa128bdfb684da167e74e072d0a056baa7d06d9f280291e2839b0fc9", "matches": 20, "medianMs": 0, "commonCount": 0, "perMinute": 9.31, "allMedianMs": 3936.0, "rssGB": 3.513892864, "scores": [1, 4, 4, 5, 2, 4], "templateErrors": 0},
  {"name": "Gemma 4 E4B", "size": "E4B", "quant": "Q8_0", "sha256": "49008e7cc7edadf154c8748904a89ee86eb6905d220aac568f6b7b92ca6aa0c6", "matches": 19, "medianMs": 0, "commonCount": 0, "perMinute": 26.01, "allMedianMs": 1173.0, "rssGB": 8.859090944, "scores": [3, 1, 3, 5, 4, 3], "templateErrors": 0},
  {"name": "Ministral 3 3B", "size": "3B", "quant": "Q8_0", "sha256": "70c6e5b77435062a46bfa3f0b9fa21744a10161ed23eabe9fdc47b3fb6711ad3", "matches": 13, "medianMs": 0, "commonCount": 0, "perMinute": 20.38, "allMedianMs": 637.0, "rssGB": 5.857001472, "scores": [3, 2, 2, 2, 1, 3], "templateErrors": 2},
  {"name": "K2 Horizon 3.7B", "size": "3.7B", "quant": "Q8_0", "sha256": "8203991019c36dd618145aa76246097252e45283a4f75c0991a0ce902a0ad7d3", "matches": 13, "medianMs": 0, "commonCount": 0, "perMinute": 12.44, "allMedianMs": 867.5, "rssGB": 8.359936, "scores": [3, 0, 3, 1, 2, 4], "templateErrors": 0},
  {"name": "LFM3 VL 2B", "size": "2B", "quant": "Q8_0", "sha256": "e138e54189a751d90ea8c0b236360490613ecd465d28d68fa6094d3db7fa6727", "matches": 10, "medianMs": 0, "commonCount": 0, "perMinute": 17.46, "allMedianMs": 640.5, "rssGB": 2.44948992, "scores": [2, 0, 1, 2, 2, 3], "templateErrors": 0},
  {"name": "Granite 4.2 3B", "size": "3B", "quant": "Q8_0", "sha256": "fbe986738041418e26de9e123ba740cb654931f85bf572a71bd01f9e6b85e53d", "matches": 9, "medianMs": 0, "commonCount": 0, "perMinute": 12.69, "allMedianMs": 490.5, "rssGB": 5.65854208, "scores": [2, 0, 1, 1, 2, 3], "templateErrors": 0},
  {"name": "LFM3 1.7B", "size": "1.7B", "quant": "Q8_0", "sha256": "8f6b24182258205e9e01e21f1f24a1f208c1e8115578825d202ce39976af20b6", "matches": 4, "medianMs": 0, "commonCount": 0, "perMinute": 4.47, "allMedianMs": 1381.5, "rssGB": 2.454503424, "scores": [0, 0, 1, 0, 0, 3], "templateErrors": 0},
  {"name": "Nanbeige 4.3 3B", "size": "3B", "quant": "Q8_0", "sha256": "ce7e36fe9782fbe45d960d3dcca0fce46026b7cffdc7c209ddb8b10b75aad097", "matches": 4, "medianMs": 0, "commonCount": 0, "perMinute": 1.08, "allMedianMs": 3993.5, "rssGB": 7.904591872, "scores": [0, 0, 0, 0, 0, 4], "templateErrors": 0},
];
