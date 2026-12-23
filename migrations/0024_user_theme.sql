-- The theme an account chose for the interface. NULL until it chooses one: each browser then keeps its own choice.
ALTER TABLE users
    ADD COLUMN theme text
        CHECK (theme IN ('system', 'light', 'dark'));
