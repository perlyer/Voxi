use voxi_domain::ConversationId;

#[test]
fn conversation_id_is_uuid_v7_and_round_trips() {
    let id = ConversationId::new();
    assert_eq!(id.as_uuid().get_version_num(), 7);
    assert_eq!(ConversationId::parse(&id.to_string()).unwrap(), id);
}
