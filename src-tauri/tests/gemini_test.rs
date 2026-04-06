use jarvis_lib::gemini::{
  build_audio_message, build_function_result_message, build_setup_message, FunctionResult,
};

#[test]
fn test_setup_message_structure() {
  let msg = build_setup_message("models/gemini-2.0-flash-live");
  let setup = &msg["setup"];

  assert_eq!(setup["model"], "models/gemini-2.0-flash-live");

  let modalities = setup["generation_config"]["response_modalities"]
    .as_array()
    .unwrap();
  assert_eq!(modalities.len(), 1);
  assert_eq!(modalities[0], "AUDIO");

  let voice_name = &setup["generation_config"]["speech_config"]["voice_config"]
    ["prebuilt_voice_config"]["voice_name"];
  assert_eq!(voice_name, "Aoede");

  // Verify system instruction exists
  let sys_parts = setup["system_instruction"]["parts"].as_array().unwrap();
  assert!(!sys_parts.is_empty());
  assert!(sys_parts[0]["text"].as_str().unwrap().contains("Jarvis"));

  // Verify tools contain both function declarations
  let tools = setup["tools"].as_array().unwrap();
  let declarations = tools[0]["function_declarations"].as_array().unwrap();
  let names: Vec<&str> = declarations
    .iter()
    .map(|d| d["name"].as_str().unwrap())
    .collect();
  assert!(names.contains(&"send_to_agent"));
  assert!(names.contains(&"read_agent_status"));
}

#[test]
fn test_audio_message_encoding() {
  let pcm: Vec<i16> = vec![0, 1000, -1000, i16::MAX, i16::MIN];
  let msg = build_audio_message(&pcm);

  let chunks = msg["realtime_input"]["media_chunks"].as_array().unwrap();
  assert_eq!(chunks.len(), 1);
  assert_eq!(chunks[0]["mime_type"], "audio/pcm;rate=16000");

  // Verify base64 decodes back to original PCM
  let b64 = chunks[0]["data"].as_str().unwrap();
  let decoded = base64::Engine::decode(
    &base64::engine::general_purpose::STANDARD,
    b64,
  )
  .unwrap();
  let round_tripped: Vec<i16> = decoded
    .chunks_exact(2)
    .map(|c| i16::from_le_bytes([c[0], c[1]]))
    .collect();
  assert_eq!(round_tripped, pcm);
}

#[test]
fn test_function_result_message() {
  let result = FunctionResult {
    id: "call-123".to_string(),
    name: "send_to_agent".to_string(),
    response: serde_json::json!({"status": "ok", "output": "done"}),
  };
  let msg = build_function_result_message(&result);

  let responses = msg["tool_response"]["function_responses"]
    .as_array()
    .unwrap();
  assert_eq!(responses.len(), 1);
  assert_eq!(responses[0]["id"], "call-123");
  assert_eq!(responses[0]["name"], "send_to_agent");
  assert_eq!(responses[0]["response"]["status"], "ok");
}
